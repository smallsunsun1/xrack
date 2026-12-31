# VS Code and live preview

[Back to the project README](../README.md)

See [XRack DevTools](devtools.md) for the native CLI and MCP server, saved
source checks, local Studio drafts, Windows and Unix Live inspection, and
registered tests. The Node Live server below retains its original Unix
protocol and tool names.

## VS Code

Use **XRack: Run Native Cargo Preview** in a trusted application workspace to run the saved Cargo app and load its registered [native controls](custom-items.md#discover-a-package-and-register-its-implementation). An ordinary source preview only knows the public interface.

Open an `.xr` file and type `Math.`, `Strings.`, `Model.`, `Colors.`, `Dates.`, `I18n.` or `Log.` to see available functions and constants. Hover over a symbol for its documentation or open a call for parameter hints. See the [extension guide](../crates/xrack-lsp/vscode/README.md) for navigation, rename and diagnostics.

The platform VSIX and C++ SDK ship standard modules under `share/xrack/ui`. For example, type `import { Canvas2D } from "xrack/ui/canvas.xr";` to explore module path completion, imported names and **Go to Definition**. You can also select an auto-import suggestion while entering a component name. Python's `xrack.load_file()` and `xrack.stubgen` resolve the modules from the active Python environment.

For motion, import `AnimationSequence`, `AnimationStep` and `SpringCurve` from `xrack/ui/animation_sequence.xr`. The language server resolves aliases and can show the signature of `item-progress(name: string, index: int)`. For [selection gestures](models.md#rangegesturehandler), import `RangeGestureHandler` from `xrack/ui/range_gesture.xr`. Preview the [deal](../examples/layout/deal.xr) and [hand](../examples/layout/gestures.xr) separately to check animation timing and pointer input.

To pin a workspace to an installed C++ SDK, set `xrack.server.path` to its `bin/xrack-lsp` executable (`xrack-lsp.exe` on Windows). Use a matching compiler and language server.

The editor tracks bindings and handlers within each item. After `Tumbler { model: ["a"]; }`, completion in that body omits `count`. Editing the name of an existing binding keeps that name available. On an `ItemDelegate`, `pressed` inserts an event handler inside the body and appears as a read-only property on a receiver. With a string model, `ComboBox.current-value` accepts and returns a string. For `Tumbler` and `PathView` with a count or string model, link `current-index` to your own property to read the selection. Their direct selection observations require a record model. For a record-backed `ComboBox`, the selected value and `value-selected` handler follow the type of the value role.

In `Button {` or other controls, you can see built-in properties and events of this type that can be bound, or you can enter an attribute prefix filter. Candidates are determined by the current control and the inherited built-in base category. Enter `x`, `y` or `anchor-r` the coordinates and anchors at the applicable layout position. When using the example of a custom component, the plenaries provide the publicly available input and applicable layout properties of the component. After binding `Action`, the activation logic of the button is written in `Action.activated` and the button can still complete interactive events `pressed`, `released`.

Select the attribute to insert the binding template. Edit has been bound to complete the original value. Select `clicked` or the return of a custom component to insert a processor template. Template follows the parameter name in the statement and shows the type of return. `close-requested` The template has an editable Boolean return value. Enter `self.`, `root.` or control ID points in the expression to complete the readable properties of the object, including `frame-count`, `has-focus` and `layout-width` read-only run-time status. Press **Ctrl+Space** to reopen completion at any time.

When the rear processor can be determined by `@shader-url`, the LSP will compare the WGSL `EffectUniforms` with the.xr parameter. The type does not match the diagnostic mark on the.xr binding value, and the binding in the imported component will jump to the component source file. The editor rechecks the affected document after saving the referenced `.wgsl` file. [3D Reprocessing Parameters](controls.md#sceneview3d)

Open the repository root and install the recommended Rust Analyzer and CodeLLDB extensions. Choose **Terminal → Run Task → Bazel: Generate rust-project.json** to generate the project graph. The task explicitly includes manual engine, multiplayer, GPU and example targets because `//...` skips targets tagged `manual`. Run the same command from a terminal with the following labels.

```sh
CARGO_BAZEL_ISOLATED=false bazel run //:rust_project -- //... //tests:gpu_test //tests:scene3d_test \
    //tests:engine_test //tests:custom_render_test \
    //crates/xrack:effects_gpu_test //examples/beacon-relay:effects_probe_gpu_test //examples/tidelight:tidelight_gpu_test \
    //examples/beacon-relay:particles_2d_render_test \
    //benchmarks:world_gpu_bench //benchmarks:city_gpu_bench \
    //crates/xrack-game:room_bench //crates/xrack-game:room_load_test \
    //crates/xrack-game:room_server //crates/xrack-game:secure_test \
    //crates/xrack-game:world_bench //crates/xrack-renderer-wgpu:texture_budget_test \
    //mlir/xrg:runtime-schedules //crates/xrack-renderer-wgpu:render_feature_test \
    //crates/xrack-renderer-wgpu:xrs_gpu_test \
    //crates/xrack-renderer-wgpu:xrs_shader_test //examples/game-editor:gpu_test \
    //examples/relay-outpost:grid_level_gpu_test //examples/relay-outpost:outpost_play_test \
    //examples/relay-outpost:chain_drill_clock_test //examples/relay-outpost:orbit_lock_gpu_test \
    //examples/relay-outpost:vector_stride_gpu_test //examples/relay-outpost:stride_run_gpu_test \
    //examples/relay-outpost:lane_shift_gpu_test //examples/relay-outpost:switchline_gpu_test \
    //examples/beacon-relay:play_prism_link //examples/beacon-relay:prism_link_gpu_test \
    //examples/beacon-relay:play_orbit_yard //examples/beacon-relay:orbit_yard_gpu_test \
    //examples/beacon-relay:play_twin_run //examples/beacon-relay:twin_run_gpu_test \
    //examples/beacon-relay:play_step_deck //examples/beacon-relay:step_deck_gpu_test \
    //examples/beacon-relay:play_pose_echo //examples/beacon-relay:pocket_port_gpu_test \
    //examples/beacon-relay:prism_stage_gpu_test //examples/beacon-relay:sky_rings_gpu_test \
    //examples/relay-outpost:crane_loop_gpu_test //examples/beacon-relay:pose_echo_gpu_test
```

Rust Analyzer reads the source files, generated Rust code and procedural macros from this graph. The environment variable keeps the generator and its nested Bazel commands on the same Cargo isolation setting. The generated file contains local paths and is ignored by Git. Regenerate it after changing build rules, dependencies or toolchains. Use **Rust Analyzer: Reload Workspace** if the editor still shows the previous graph.

C++ uses clangd. Run **Bazel: Generate compile_commands.json** or `python3 tools/editor/compile_commands.py`, export parameters for the MLIR bridge and dialect source from the Bazel compilation action. Mr. Script will make the TableGen file and keep the base file path, macro, C+20 and MacOS SDK parameters for Bazel. Database contains the current path, ignored by Git.

This workspace selects clangd from `PATH`. MacOS please use the current Xcode/ SDK compatible clangd, which can be checked `clangd --version`. The old clangd may not be able to parse the libc++ header file of SDK, even if the Bazel construction is normal. Rediagnosing VS Code can be done after changing the clangd path.

Android host code is based on Kotlin, built by Bazel `kt_android_library`. VS Code recommends the installation of Kotlin by Jetbrains. Android SDK, Concord, AndroidX dependent and generated `R` classes are based on the Bazel build results. [Jetbrains Kotlin Language Service](https://github.com/Kotlin/kotlin-lsp)

Android Java test applications can continue to be extended with Red Hat Java. Run **Bazel: Set up Android Java IntelliSense** or execute `python3 tools/editor/android_java_editor.py`, refresh the `android.jar` download from Bazel and generate resource class JAR.

Default build tasks **Bazel: Build Counter**; **Bazel: Run Counter** Opens a window, **Bazel: Test workspace** runs a general test, **Bazel: Test native GPU** runs a test that requires a graphic card and font. F5 Build debug version and start CodeLLDB using **XRack: Debug Counter**. Can not open message

### StackView navigation

Type `navigation.` in a handler to see the stack commands and their parameters. In `initial-page` or a command such as `navigation.push("details")`, use completion inside the quotes to choose a page declared on that stack. When editing a path such as `navigation.reset-to(["home", "details"])`, completion excludes IDs already listed with the same argument. A distinct argument lets you reuse a page. Dynamic arguments are checked when the path is committed.

Go to Definition, Find All References and Rename connect a `StackPage` ID to its literal uses in navigation commands and `initial-page`. Route names computed at runtime or stored in application data need a separate migration when you change a page ID. [Mobile session restoration](../examples/mobile-session/README.md)

In `navigation.push("details", "57")` completion and rename treat only the first string as a page ID. The same applies to the first list of `reset-to(path, arguments)` and `push-pages(path, arguments)`. Signature help shows the optional second parameter on `pop-to`. Use `details.entries` and `details.entry-index` to select an editor for one record. [Independent page state](controls.md#independent-state-for-repeated-pages)

### Debug generated MLIR

Install recommended LLVM MLIR extension, run **Bazel: Build XRack MLIR LSP**. Workspace `mlir.server_path` pointed to `bazel-bin/mlir/xrack-mlir-lsp-server`. Windows Add `.exe` at the end of this path. The MLIR extension will start this service, built by Bazel LLVM, in the working area.

```sh
mkdir -p .tools/ir
bazel run //:xrackc -- --emit mlir examples/counter/counter.xr -o .tools/ir/counter.mlir
```

Opens `.tools/ir/counter.mlir` to see components outline, SSA jump and reference, dialect completion and modular level diagnosis. Click on the components, properties, echoes and named control references to jump to the IR declaration, and keep `loc` jump back to the original `.xr`. Replace `--emit mlir` with `--emit mlir-raw` to view the output before optimization.

### Live preview

The interpreter preview host keeps a compiler session across edits. The
session reuses syntax trees of unchanged inputs while resolving the current
import graph, including unsaved editor buffers. A successful load stages
the replacement until activation. Invalid edits keep the active component
and its state. Semantic analysis, MLIR generation and validation still run
for each submitted source snapshot.

Builds a preview host in the repository `bazel build //crates/xrack-preview`, or installs a platform VSIX. Run **XRack: Open Live Preview** after opening `.xr` file. The host will read the current editing of the buffer zone and the imported files that are open, perform validation and optimization, and create components from the interpreter. You can click the button, or you can click the text box to enter or paste. Preview supports PNG, SVG, Nine Palace Images and GIF. Following the edit of the host and GPU renderer, an interactive image is left when the syntax error occurs. Expands the preview path that generates Rust when using controls, resources or operations that are not yet covered by the interpreter.

A window with a `gamepad-changed` correction can receive the handle recognized by the browser as a standard map in the preview. Click on the preview panel to give it focus, and then click the pole or press the bottom button. A loss of focus, switch preview window or heat load releases the old input. When the layout is refreshed, the preview will maintain the short and release order already taken. You can use [Input Relay](../examples/beacon-relay/input-relay.xr) to verify movement, recording and key capture, or [Gap Runner](../examples/relay-outpost/gap-runner.xr) to verify a 3D jump.

When editing the same document and component in the interpreter preview, the interactive written-in publicly acceptable properties are brought to a new image, such as the 3D camera angle and the machine switch. In-situ changes to the publicly written list font volume will also preserve content and line markings, such as the 3D particle eruptions recorded in `Model.append`. The rest of the properties are tied to the new source code. Toggles the initial value of a new scene for a file or component.

Builds the host from the source code `bazel build --config=media //crates/xrack-preview` when previewing `SoundEffect` or `MediaPlayer`. Platform VSIX is built into the media backend. Opens [SoundEffect Example](../examples/sound_effect/sound_effect.xr), waits for sound to load to click on the button, or focuses on the preview panel and press F2.

The interpreter preview provides **Inspect** button. Click to view the scene tree of the current window, the element ID, the visible boundary, the disabled state, the current focus and the list of public attributes of the main component. The text of the password control will not be included in the check result.

Select the example of the model in the medium **3D Edit** by looking at the index of actual hits, the index of the glTF grid node, the world's origin, the variable base vector, the colour and the four custom data channels. You can also select a model from the scene tree, then enter an index and click **Inspect instance**. Grid Node Index `-1` is used for models without glTF nodes. The example count is calculated by current camera, LOD, layer and model filter, **Go to source** opens a model statement with the example. [Case-by-case interactive examples](../examples/puzzle3d/viewport_ui_depth.xr)

Rust host can `xrack_interpreter::load_mlir_file` load the MLIR text. The list of pictures, fonts and translations is broken down by the directory where the MLIR file is located, and the Fluent file by the directory where the list is located. Creates a stand-alone instance `Program::create` and then operates an open interface `Instance::get`, `set`, `on`, and `invoke`. Dynamic instance realization `xrack_runtime::Component`. When host calls require access to components, you can capture a weak reference `Instance::as_weak()` to return and use `upgrade()` to get examples of survival at execution. If the host has available resources, it can be provided through `Program::from_module_with_assets`. Use `Program::create_with_locale` to enter the shared language environment at creation.

`Instance::string_model`, `record_model` and `touch_points_model` returns the shared model. The host can pass. `RecordList::from_model` Existing record model for packaging, reuse `Instance::set` Bind to writable properties, and keep models and line identities.

### Pause and step a live simulation

Choose **Pause clocks** in **XRack: Open Live Preview** to freeze `GameClock`, `FrameAnimation` and `Timer` callbacks across the preview windows. Clicks, key presses and other input still reach the game. The paused panel shows up to 16 game clocks in the selected window. In the main window it also highlights changes to up to 128 cached public properties. Reading the panel leaves unevaluated bindings alone.

The panel shows scalar values, colors, points, vectors, quaternions, 2D and 3D transforms, enum variants and text. A transform shows its origin (`O`) and basis columns (`X`, `Y`, and in 3D, `Z`). For enums, the watch tracks the variant name only. String previews show the first 256 characters and are hidden when the displayed tree contains a password control.

**Step** advances all windows to the next active fixed tick, including any accumulated fraction and the clock's time scale. With a 60 Hz clock and a 30 Hz clock that started together, the second clock advances every other step. A clock with zero time scale stays stopped. If there is no active fixed clock, each step advances the simulation by approximately 1/60 second. **Resume clocks** continues from the displayed time. Pointer gestures, UI transitions, media and renderer work use their ordinary timing.

Select a property and choose **Next change** to advance until its displayed value changes. The preview checks the value after each step, with a limit of 120 steps per search. **Stop** lets the current step finish. Selecting another property or changing preview windows cancels the search.

In [Chain Drill](../examples/relay-outpost/chain-drill.xr), pause the preview clocks before clicking **Light** and **Heavy**. With the **Fixed** driver, select `hits` and choose **Next change**. At step 4 the first hit lands with Heavy still buffered. Select `move` and choose **Next change** to see the follow-up start at age zero on step 8. Watch `hits` again to see the second hit leave the target with eight hull points at step 13. The game's own **Pause** button stops its clock registration, so leave that button in its playing state for this exercise.

The controls are available in the interpreter's live preview. Reloading the same component keeps the clocks paused. The manual step counter resets unless you are recording history with **Keep game** enabled. State restoration follows the usual preview reload rules. Debug Preview uses its own breakpoint controls.

### Rewind a paused game

Choose **Pause clocks** in the main Live Preview window, then **Record history**. This control appears for interpreter games with both [save hooks](#open-game-saves-in-preview). Recording starts with the current save. **Step**, **Next change** and interactions that change the saved state add entries. Several inputs can change the game in one tick. Identical consecutive saves share an entry, so the slider counts states independently of clock ticks.

1. Open [Switchline](../examples/relay-outpost/switchline.xr), pause the preview clocks and click **Dispatch**. Turn on **Record history**.
2. Watch `reserved` with **Next change** until a train enters the siding, then watch `arrived` to run to the destination.
3. Drag the history slider back to the crossing. Release it to restore the selected state. **Back** and **Forward** move through adjacent saves without replaying inputs.
4. Click **Reverse** at the crossing and step again. A different save replaces the later states with a new branch. Repeating an identical step can follow the old branch. Use **Save Game…** to keep a position on disk before trying another route.

The preview process keeps up to 256 distinct states with an 8 MiB payload budget. Oldest states are evicted first. Each entry follows the game save file limits. **Clear history**, **Resume clocks**, replacing the component and opening another game file clear the history. Enable **Keep game** to carry it across compatible source edits. The preview imports the selected save into a fresh instance of the current program. If the import fails, the previous instance and cursor stay active.

Only values exported by the game can be restored. Include clock seeds, pending actions, reservations and any random state needed for deterministic playback. Keep the exporter free of side effects. Pointer hover, keyboard focus, audio, external I/O and other process state are outside the save. Recording is unavailable during debugging, in a stage editor or while another preview window or dialog is open.

### State machine editing

For [GameStateMachine](controls.md#gamestatemachine-for-2d-and-3d), type an opening quote in `start`, `active` or `ticks-in` to complete state IDs. In `send` and the second argument to `send-if`, completion lists declared events. Go to Definition jumps to the matching state or event declarations. Completion also works in `GameState.parent`, `GameState.initial` and the `from` and `to` fields of `GameTransition`.

The language server reads inline record literals from the selected machine in the current document, including unsaved changes and imported aliases. Computed strings and models supplied by application code are resolved at runtime. [Orbit Lock](../examples/relay-outpost/orbit-lock.xr) shows the supported form.

### Keep a game running across edits

In Live Preview open [Orbit Lock](../examples/relay-outpost/orbit-lock.xr), turn on **Keep game**, pause the clocks and start a round. Watch `aligned` until it becomes true, then click **Lock signal**. Change the heading in the unsaved editor. The new layout should show one lock and the same remaining time. **Step** advances from the restored game tick. With recording off, the manual step counter counts steps since the edit.

**Keep game** is off by default. The option appears for an interpreter preview of a main window with both `export-save() -> [string]` and `import-save(tokens: [string]) -> bool`. The preview calls the active game's exporter and passes a nonempty save to a fresh instance of the same component in the preview process. It does not write a file. Keep export free of gameplay side effects. An empty list means there is no run to transfer. The same size limits apply as for game save files.

Include every value you want to keep in the save. The new instance starts from its own declared inputs to avoid sharing mutable models with the old game. If loading fails, the old game stays active. Fix the edit or turn off **Keep game** to retry with normal preview state restoration. Switching components clears the option. Stage editing, Debug Preview and the compiled fallback use their existing reload behavior.

### Open game replays in preview

Opens [Drift Replay](../examples/beacon-relay/drift-replay.xr) a real-time preview. Select `.replay.json` from the toolbar **Open Replay…** the primary game, and then click **Step** or **Play** in the game after loading. If there is a difference at a given step, you can look directly at the fields, the expected and the actual values of the game report. Use **Save Replay…** to export the current recording to a local file.

The main interpreter preview displays the corresponding file button after the component exposes `public function import-replay(tokens: [string]) -> bool` and `public function export-replay() -> [string]`. Extension selects, reads and writes, and checks the upper limit of 1 MiB file, and then gives the JSON string array to the component. Components can be verified in format and state `GameReplayArchiveCodec` and only new playbacks are submitted after validation.

### Open game saves in preview

[Outpost Traverse](../examples/beacon-relay/outpost-traverse.xr) Supports reading or saving `.save.json` through **Open Game Save…** and **Save Game…**. Turns off the preview and reopens the archive to restore the player position and hatch status. The toolbar displays the corresponding operation by the turnback of the component `import-save(tokens: [string]) -> bool` and `export-save() -> [string]`. The file uses a series of JSON strings with a 1 MiB cap. [Partition Archive Usage](controls.md#chunk-world-saves-with-chunkworldsavecodec)

**Switchback Sprint** and **Rover Relay** use the same save controls for their best ghosts. Finish a race, choose **Save Game…**, then close and reopen the preview. **Open Game Save…** restores the best route and timed splits and starts a new attempt with the ghost visible. Use the save for the matching course revision. [Ghost archive API](controls.md#raceghost2d-and-raceghost3d)

<a name="在预览里编辑和保存关卡"></a>

### Edit and save stages in preview

Opens [Marker Workshop](../examples/beacon-relay/marker-workshop.xr) a real-time preview. Open **Open Stage…** with `.xrstage`, drag the map to modify the wall, dot **Go to supply** try to run and use **Save Stage…** to write to the level file. If the selected file contains unsaved text in VS Code, the draft will be used when it is opened. Before saving to the same document, unsaved changes in the editor need to be processed.

In the level you can switch **Floor art** and **Canopy** to draw the decorations below and above the characters, **Brush** select frames or erase them, **Rotate** and **Mirror brush** adjust the direction. Write decorations to `.xrstage` while saving. Directly open files can also be edited, and VS Code will highlight topographic symbols, tags, layering titles and the direction of the drawings. [Decorative Format](controls.md#2d-level-decoration)

The language server checks unsaved `.xrstage` edits for uneven terrain and layer rows, invalid marker coordinates, duplicate IDs and invalid frame transforms. Use **Outline** to jump to a marker or art layer. Completion suggests section headers and marker kinds.

**XRack: Open Stage Grid** opens a visual terrain editor beside the `.xrstage` file. Click a cell with **Inspect** to locate its source token. Choose **Floor** or **Wall**, then click or drag to edit the draft. Each stroke is one VS Code undo step. Entry, objective and marker cells are protected, and a stroke crossing any protected cell is rejected as a whole. **Live Preview** opens the same draft in the playable 2D and 3D views.

To play a stage using your game's rules, add `// xrack: play "./game.xr" GameLevel` to the `.xrstage` file. The path is relative to the stage and opens as an editor link. **Live Preview** uses the named exported component with the current stage draft as its `stage-text: string` input. Implement `load-stage() -> bool` for startup and `reload-stage(contents: string) -> bool` for in-place edits. Validate the draft before changing the game, then return `false` to keep the current run. An optional `stage-error: string` output explains a rejected edit in the preview.

In **Objects**, select an open cell to add a spawn, pickup, trigger or waypoint. Choose an existing marker to change its kind, ID or tag, move it to another cell, remove it, or reveal its declaration with **Go to source**. **Move entry** and **Move objective** let you pick a new floor cell for `S` or `G`. Each operation edits the draft in one undo step and retains comments and art layers. For a turn-grid stage, check **Problems** if moving a role breaks its route.

For a standard stage, add a waypoint at the landing cell, then create a **portal** and select its **Destination**. The text editor completes the destination ID and **Go to Definition** opens the target marker. Renaming a target in **Objects** updates its incoming portal links in the same undo step.

Use **Go to exit** in [Portal Crossing](../examples/beacon-relay/portal-crossing.xrstage) to cross isolated rooms through two portals. The grid and Tiled importer check whether the objective is reachable in the direction the portals are defined. While playing, editing a portal destination keeps collected pickups and replans the remaining route.

Add a **checkpoint** in **Objects** to author a respawn location. Walking or landing on its tile activates it. **Respawn** moves to the current location of that marker and keeps collected pickups. If no checkpoint is active, the player respawns at the entrance. You can move the active checkpoint in an unsaved draft and then try its new position.

Use **Save Game…** in the preview toolbar to save the active checkpoint and collected pickups to a separate `.save.json` file. When you reopen the same stage, **Open Game Save…** resumes at that checkpoint. The editor suggests a save filename beside the level, and the `.xrstage` file remains the source for level layout. The standard player checks the stage contents before restoring progress. [Stage save API](controls.md#tilestageplayer)

Use **Objects** to place a **door** on a floor tile, then add a **switch** that names it. In [Door Trial](../examples/beacon-relay/stage-doors.xrstage), click the switch in the 2D map, wait for the rover to open the door, and choose **Go to exit**. Both views show the open passage. The editor completes door IDs, jumps to their definitions and keeps incoming switch references in sync when you rename a door in the grid.

Stage diagnostics and Tiled import check for a complete route from the entry with every door initially closed. [One-Way Trial](../examples/beacon-relay/stage-one-way.xrstage) uses one portal to reach a switch and a return portal to continue through its door. Removing the return portal produces an unreachable-stage diagnostic. A search that reaches its budget is reported as unverified in the editor.

Choose **Guide to exit** in a standard stage with switches to watch the rover follow a complete route. The guide uses the current door state and the rover's position. It shows the route in both views and recalculates after a portal landing or a valid edit.

Open [Stage Campaign](../examples/beacon-relay/stage-campaign.xr) with **XRack: Open Live Preview** to play several stages in order. Use **Next stage** after reaching an exit. **Save Game…** and **Open Game Save…** also work in the campaign and restore both the unlocked levels and the active checkpoint. [Campaign API](controls.md#tilestagecampaign)

Select **BranchingStageCampaignDemo** in the preview's component menu. After Door Trial, use **Choose stage** to take either path. The picker keeps Final Relay locked until both paths have been cleared.

Open [Duo Relay](../examples/beacon-relay/duo-relay.xr) with **XRack: Open Live Preview** to try the split-screen camera. Simulate the second gamepad, drive right, and switch between **Show 3D** and **Show 2D** while both panes are active. [Split-screen API](controls.md#adaptive-split-screen)

Add `// xrack: turn-grid` on its own line to enable the turn-based scenario checks and completions. VS Code checks the scout, gate and switch roles, positive `cost=` tags, and whether the player can reach the switch with the gate closed. It suggests `scout` after `spawn`, `gate` and `switch` after `trigger`, and movement cost tags on waypoints. A line beginning with `//` is a comment in `.xrstage` files. [Turn Relay scenarios](controls.md#author-a-turn-based-grid-scenario)

Choose **XRack: Open Live Preview** directly from a `.xrstage` editor to play its current draft. Turn-grid stages use the same `GridTurnGame` rules as Turn Relay; other stages use `TileStagePlayer`. The two boards reload as you edit, and an invalid draft leaves the last playable preview active until you fix it.

In the standard stage player, an edit that keeps the map dimensions applies in the running preview. The rover keeps its position and collected pickups. If it is walking, the player recalculates its route and follows a moved exit. A rejected draft, including a new wall that would overlap the rover, leaves the current run playable. Resizing the map starts a new run. Use **Reload stage** to restart from the latest accepted draft.

In a turn-grid stage, editing a board of the same size keeps the current round, units, action points, open gate and explored cells. If an edit blocks the next step, movement stops before entering the new obstacle and spends no points for that step. Gameplay edits become part of the game's **Undo** and **Redo** history once the move settles or the next player turn begins. **Reset** loads the latest accepted board and starts a fresh match.

The main interpreter preview displays the corresponding operation for the public methods `import-stage(contents: string) -> bool` and `export-stage() -> string` of the entry component. The VS Code file selector determines where to read and write, and the component receives or returns UTF-8 text up to 1 MiB. Marker Workshop validates the import with `TileStageCodec` and updates 2D maps, 3D scenes and collisions. Desktop applications can open the same file **Open…** or `--stage PATH`. [Level Format](controls.md#text-level-objects-tilestagecodec-and-tilestage3d)

<a name="导入-tiled-地图"></a>

### Import Tiled maps

Runs **XRack: Import Tiled Stage…** on the command panel, select `.tmx`, `.tmj` or Tiled JSON maps and output parent directory. Importer creates a new `-xrack` directory, writes `stage.xr`, `stage.xrstage` and atlases, opens the generated `.xr` and starts the preview. Click on a feasible walk or **Go to exit** on the map to try. The command line can also be used `node crates/xrack-lsp/vscode/tiled-stage.js MAP.tmx OUTPUT_DIRECTORY`.

A limited positive map currently supports up to 4096 cells. TMX Layers can be used for CSV, XML diagrams or base64, JSON Layers can be used for arrays or base64. Base64 can be compressed with gzip or zlib. Layers named `Collision` or with `xr_role=collision` represent walls in non-space. By `xr_plane=above` decorating in front of the character. The flipping and rotation of the figure will be converted by the Gild rule of Tiled. [Tiled TMX Map Format](https://doc.mapeditor.org/en/stable/reference/tmx-map-format/) · [Tiled JSON Map Format](https://doc.mapeditor.org/en/stable/reference/json-map-format/) · [Tiled Global Chart ID](https://doc.mapeditor.org/en/stable/reference/global-tile-ids/)

The same layer can use multiple PNG collections, including external `.tsx` and `.tsj`. The photo path of the external atlas statement relative to the statement document. Importer types the size of the size that is used into a compact image and renumbers it to keep the original layer and direction. VS Code uses the `xrackc` attached to the plugin. Imports native XML maps, original XML Atlass or maps that need to be combined with multiple atlases using the Node command line, you can use `XRACKC` to point to the compiler. [Original TMX sample](../examples/beacon-relay/tiled-native.tmx) · [Multiple Atlas JSON Samples](../examples/beacon-relay/tiled-multi.tmj)

Mark with point objects `entry`, `exit`, `spawn`, `pickup`, `trigger`, `waypoint`, `portal`, `checkpoint`, `door` or `switch`. Set a portal's string `target` property to the name of a portal or waypoint, and set a switch's `target` to the name of a door. The importer retains the name and optional `tag` for pickups, triggers and checkpoints. When the entry or exit is omitted, the importer selects a pair of connected open spaces. VS Code uses the unsaved draft of the current map and maintains the existing output directory. [Tiled map example](../examples/beacon-relay/tiled-stage.tmj)

#### Import a Tiled platformer

Set the map's string property `xr_mode` to `platformer` in [the sample TMX](../examples/beacon-relay/tiled-platformer.tmx) or your own finite orthogonal map. Use a tile layer named **Collision**, or set its string property `xr_role` to `collision`. In the tileset, set `xr_collision` on tiles that need a special shape. The values are `solid`, `none`, `one-way`, `rise-right` and `rise-left`. Untagged nonempty collision tiles are blocks.

Use two point objects with classes `entry` and `exit`, placed at or just above ground. The player probes one tile down at each point. A horizontal flip swaps the slope direction. The importer checks the transformed triangle and reports its cell if it faces the ceiling, or if a transform moves a one-way collision face away from the top. [Tiled tile transformations](https://doc.mapeditor.org/en/latest/reference/global-tile-ids/)

Run **XRack: Import Tiled Stage…** with the map. The generated `stage.xr` uses [TilePlatformPlayer](controls.md#tileplatformplayer) and the packed PNG atlas when the source has artwork. Use the arrow keys to play, switch on **Collision** to inspect the imported shapes, and try **Go to exit** to test a route. To import and run the sample as a native Rust application, use `bazel run //examples/beacon-relay:play_imported_platformer`. Top-down maps continue to produce `stage.xrstage`.

For stage objects, add `checkpoint` and `pickup` point objects and `hazard` rectangles in Tiled. Place checkpoints at or just above ground and keep hazard rectangles unrotated. Give objects unique names for stable progress across edits. A pickup can also carry a string `tag` for game logic. In [the platformer objects sample](../examples/beacon-relay/tiled-platformer-objects.tmx), run right to collect the first item and activate the checkpoint. Walk into the red hazard to respawn, then jump over it to reach the second item. The native sample uses `bazel run //examples/beacon-relay:play_imported_platformer -- --objects`.

#### Reimport a Tiled platformer

Put game logic, custom controls and styling in `stage.xr`. The reimport command owns `terrain.generated.xr` and records the source map in `.xrack-tiled.json`. Open the bundle's `stage.xr` and run **XRack: Reimport Tiled Platformer**. The command uses the latest Tiled source, including the unsaved buffer when open in VS Code. It publishes a new terrain module and reuses an atlas revision when its image is unchanged. An invalid map or an edited generated module leaves the previous terrain playable.

The open preview reloads the generated terrain with the same entry component. It keeps the player's position and velocity when the map dimensions, body size and current footprint remain valid. If the new layout blocks that position, the player returns to the entry. An active route is planned again against the new map after the player has ground support.

From the command line, use `node crates/xrack-lsp/vscode/tiled-stage.js --reimport path/to/map-xrack`.

### Test a moving 3D destination

Open [Traverse Relay](../examples/relay-outpost/traverse-relay.xr) in Live Preview. Choose **Track beacon**, then choose **Move beacon** while the character is jumping or after it arrives. Watch the route request count and the final position to see when [the navigator](controls.md#reach-moving-targets-and-replan-3d-routes) chooses a new route.

In [Obstacle Relay](../examples/relay-outpost/obstacle-relay.xr), start **Go to beacon** and choose **Close lane** before the character reaches the gate. The character takes a side lane using the same baked mesh. Try **Seal passage**, then **Open gate** to see an unreachable request resume. [Obstacle API](controls.md#dynamic-obstacles-on-a-3d-navigation-mesh)

Enable **Approach blocked goals** before sending the character through a sealed passage. The preview shows the character walk to the reachable edge and wait. Choose **Open gate** to let the same request finish. [Partial-route API](controls.md#partial-routes-on-a-3d-navigation-mesh)

Open **Passage Relay** and choose **Dispatch both**. The preview shows which courier holds the crossing permit and how many are waiting. Choose **Withdraw East** while East is queued to watch West finish and the queue empty. [Passage Relay](../examples/relay-outpost/passage-relay.xr) · [Passage API](controls.md#reserve-a-shared-3d-passage)

Open **Cross Dock** and dispatch the rovers along intersecting or head-on routes. Choose **Raised deck** to see how many candidate moves the planner rejects at the marked walkable edges. The rovers continue to their original docks. [Cross Dock](../examples/relay-outpost/cross-dock.xr) · [Local avoidance API](controls.md#local-avoidance-for-3d-ground-navigation)

In **Aisle Crossing**, dispatch the two carts and choose **Close lane** before either reaches the crossing. The colored dots show the updated tile routes as the carts detour to their original docks. [Aisle Crossing](../examples/beacon-relay/aisle-crossing.xr) · [Tile navigation and avoidance](controls.md#local-avoidance-for-2d-tile-navigation)

Open **Sensor Patrol**, select **Corner**, then cycle the sensor shape. The preview shows when the same relative corner position falls inside the rectangle and outside the rounded sensor. [Sensor Patrol](../examples/beacon-relay/sensor-patrol.xr)

Choose **Center**, then **Add partner** to see both occupants in **Sensor Patrol**. Moving the first scout **Outside** leaves the partner in the snapshot. Open the inspection panel to read the current count, handles and tags. [Area2D occupancy](controls.md#2d-trigger-areas)

In **Sensor Patrol**, select **Outside**, then **Dash**. The scout crosses the sensor between displayed poses. Watch the entry percentage for first contact along the dash and the crossing count. Choose **Teleport** to reposition it and retain the previous crossing count. [Area2D crossings](controls.md#2d-trigger-areas)

In **Tempo Relay**, choose **Save**, let the two bodies roll, then use **Pause menu** and **Retry**. The displayed game tick and each marker's position and angle return to the checkpoint. Close the menu to resume motion. [Tempo Relay](../examples/beacon-relay/tempo-relay.xr) · [Rigid-body checkpoints](controls.md#rigid-body-motion-checkpoints)

In **Buoy Pool**, reserve slots, deploy a buoy and cycle **Sphere → Box → Box · 90°**. Use **Scan buoy**, then change **Mask off** to **Mask on** and back to see exit and entry counts in both views. **Save → Recall all → Restore** brings back the saved poses, sensors and remaining lifetimes. [Buoy Pool](../examples/beacon-relay/buoy-pool.xr)

In **Entity Hangar**, mount the loader and synchronize the entity. Select the 3D bay and synchronize again, then unload the loader. The cargo body and sensor leave the shared worlds. Select **Reserved group** before synchronizing to also test an occupied destination. [Entity Hangar](../examples/beacon-relay/entity-hangar.xr) · [Physics groups owned by components](controls.md#physics-groups-owned-by-components)

In **Rig Hangar**, mount and synchronize the rig, then open the gate and advance it with **Step 12**. A repeated synchronization keeps the motor running. Select the 3D bay and synchronize to rebuild the assembly there, or unload the rig to release the joint and its bodies. [Rig Hangar](../examples/beacon-relay/rig-hangar.xr) · [Component-owned joint assemblies](controls.md#component-owned-joint-assemblies)

Choose **Save motion** while the gate moves. After mounting a new rig or migrating to the other bay, choose **Restore motion** and step again. The recreated joint drives the gate from the saved position. [Motion checkpoints for joint assemblies](controls.md#motion-checkpoints-for-joint-assemblies)

In **Drift Yard**, **Launch** and **Step 24** move pucks through the planar and spatial physics worlds. Both hit counts increase when pucks reach the wall. **Save → Clear → Restore** recreates the bodies and brings back their saved positions and velocities. [Drift Yard](../examples/beacon-relay/drift-yard.xr)

Use **Record**, then launch and push a puck while stepping the simulation. After **Stop → Replay**, step the recording again. **Replay matched** confirms that the recorded checkpoints and the physics state agreed. [Checkpoint replay](controls.md#checkpoint-replay-for-fixed-step-games)

Choose **Run** to play Drift Yard in real time. Use WASD, arrow keys or the left stick to steer, and L or the gamepad's south button to launch. The preview releases held keys when its keyboard input loses focus or the view is hidden. A recorded run can be played back with **Replay → Run**, or inspected in batches with **Step 24**. [Drift Yard](../examples/beacon-relay/drift-yard.xr)

Enter a boundary in the replay controls and choose **Seek** to inspect that point in the run. Choose **Branch** to resume recording from the selected point. **Stop → Replay** then verifies the new recording in both physics worlds.

Choose **Queue launch** to launch a puck after 42 simulation ticks. Use **Step 24** to advance while paused, or **Save → Cancel next → Restore** to test restoring an unfinished countdown. [Fixed-step game scheduler](controls.md#fixed-step-game-scheduler)

In **Motion Strike**, choose **Step 1 second** to sweep across a thin target in both viewports. Choose **Add cover** and repeat to see the hit volumes stop at the wall. [Motion Strike](../examples/relay-outpost/motion-strike.xr) · [Swept attack volumes and cover](controls.md#swept-attack-volumes-and-cover)

In **Fade Relay**, charge the relay at the dock, enter the ridge station and return. The dock Loader mounts again with its saved charge count. Use **Save rooms** and **Restore rooms** to check that both rooms and the entrance are restored. [Fade Relay](../examples/beacon-relay/fade-relay.xr) · [Revisitable rooms](controls.md#revisitable-rooms-and-world-saves)

In **Trigger Patrol**, move Alpha and Beta into the same 3D sensor. Inspect `count`, `occupants` and `reported` to compare the declared trigger state with the physics query. Disable the sensor or remove a scout to watch the lists update. [Trigger Patrol](../examples/puzzle3d/trigger-patrol.xr)

#### World Inspector

Create **Pocket Port** with **XRack: Create 2D/3D Game Project…** or open [pocket-port.xr](../examples/beacon-relay/pocket-port.xr). Run **XRack: Open World Inspector**. Choose a named [GameWorld](controls.md#gameworld-rooms-and-prefabs) in an exported window. The panel runs its own interpreter instance and reads unsaved buffers. Restarting or editing a scene dependency starts a fresh game.

1. Click **Charge** and **Store** in the embedded game. Select `power-box / cell`. Click **Carry** and **Cross to Ridge**. The battery and cell keep their tickets as both views change rooms.
2. Click **Park**, then cross back. With **Show inactive** checked, the dormant cell displays its saved local pose. On the ridge it gets a new ticket and shows its composed coordinates again. **Recall** restores the checkpoint.
3. Filter by placement, part or kind. **Go to placement** selects `power-box` in the window. **Open prefab** selects `cell` in [port-kit.xr](../examples/beacon-relay/port-kit.xr). **New beacon** creates a runtime placement with a link to its prefab. Select `reserve / bulb` and choose **Retire → Rebuild**. The tree keeps the same selection and the ticket changes. The editor only offers source jumps when it can resolve a declaration.
4. Type a quote in `world.enter("")` for rooms. In `world.find("power-box", "")` only parts of the battery are suggested. The same room and prefab suggestions work in `world.instantiate(...)`. A prefab part’s `parent` field suggests eligible parts in the same tree, including later declarations. It excludes the current part and its descendants. Go to Definition follows imported library aliases, including unsaved edits.

The panel reads up to 2,048 parts, including inactive and removed parts. It displays integer values and tickets exactly and omits custom payloads. Select a part in **Recent changes** to reveal it in the tree and clear the filter. The list compares successive samples and can miss intermediate actions between frames. The inspector adds its query to a private copy in memory and never saves that query in the project.

To edit the layout and keep playing, open **Live Preview** and enable **Keep game** there before editing. Pocket Port exports its world and validates it in the new instance. The carrier, charge and runtime placements survive a compatible edit. A mismatched `world-id` fails the import and leaves the previous game running. Each panel owns its own session.

#### Inspecting compound colliders

Open **XRack: Open World Inspector** on [Pocket Port](../examples/beacon-relay/pocket-port.xr). Check **Colliders** and select `scout / body`. The running scene keeps its current room. Solid cyan outlines mark bodies, dashed amber outlines mark sensors and green marks an overlap.

1. Click **Crew →** three times. The 2D and 3D counts each reach one. Click a contact beneath the image to select the other part. **Recent changes** shows the contacts that started or ended between inspected frames. Click **← Crew** once to leave the sensor.
2. Click **Edit layout** and select `pier / base`. Drag a colored square on either outline to resize around its center. Red, green and blue correspond to X, Y and Z. The wireframe follows the drag. Release writes one unsaved edit and refreshes the simulation. Escape cancels it. An axis pointing directly at the camera, or a rotated child with nonuniform parent scale, may need numeric input.
3. Set **2D size** X to 80 and click **Apply**. Click **Play**, then **Crew →** twice. The map now detects the courier earlier. Change the sensor mask to 0 in the editor to see both contacts disappear. Use **Undo** and **Redo** for source edits.
4. Select `scout / body` in **Edit layout**. Choose **2 / 2 · Sphere** in the shape list. Resize the head with its red grip. Its three diameters stay equal. Choose the capsule and use the green grip to change total height. A green contact outline identifies the entire collider, even if just one primitive touched the trigger.
5. Choose a kind alongside **Add shape**. Set its local offset and size and click **Apply**. All shapes in the collider share its role, layer and mask. **Remove shape** drops the selected primitive. Removing the last one removes the collider and keeps the part. Copying a placement with the same prefab carries its shapes, and deleting the placement removes them together.

If an older project uses a flat inline list of boxes, open the inspector and click **Upgrade box declarations**. The editor adds missing imports and moves each box's size and offset expressions into a one-element `shapes` list in one unsaved edit per world. Choose **Edit layout** and click **Undo** to restore the old declarations. Move internal comments outside the records first. For computed lists, migrate the record constructors in source.

The editor can insert the `WorldCollider`, `WorldShape` and `WorldShapeKind` imports and a literal `colliders` list. It preserves aliases and edits individual numeric literals. Computed tables remain read only. Inside a collider declaration the language server completes `id` from the world's placements and `part` from that placement's prefab. Go to Definition follows the part into the open prefab library. See [GameWorld compound colliders](controls.md#gameworld-compound-colliders) for units and event order.


#### Inspecting rigid bodies

Open [Pocket Port](../examples/beacon-relay/pocket-port.xr) with **XRack: Open World Inspector**. Check **Colliders**, select **Dynamics** and pick `scout / body`. In Play, click **Jump** in the map. The inspector reports mass, velocity, angular velocity and whether the body is awake. Gold arrows project velocity into each viewport. Their length is capped to keep the display readable.

1. Click **Edit layout** to start a paused copy of the room. Leave Y at 4.8 and click **Impulse**. A 1 kg courier starts at 4.8 m/s. Click **Step** to advance 1/60 s and see gravity reduce that speed.
2. Click **Run**, then **Pause**. The clock reports committed steps and simulated time. The preview limits each request to four steps and waits for its image and telemetry before advancing again.
3. Click **Reset** to discard the simulation. Set mass to 2 and click **Apply**. Apply the same impulse. The initial speed now reads 2.4 m/s. The simulation never writes sampled poses into your document. **Apply**, **Add rigid body** and **Remove rigid body** use the inspector's source history.
4. Reset and select `dock / deck` to edit friction and restitution. To try free 3D motion, select the courier, switch to **Spatial**, set the gravity multiplier to 0 and enter an initial Z velocity. Click **Apply** and **Step**.
5. For another placement, give its root a shape and select **Body** in the Shapes tab. In **Dynamics** click **Add rigid body**. Remove that profile before switching to **Sensor** or deleting its last shape.

The language server resolves `WorldRigidBody.id` against placements and completes `WorldBodyMode` through import aliases. Literal profiles can be edited in the panel. Calculated settings stay in source. See [GameWorld rigid bodies](controls.md#gameworld-rigid-bodies) for the simulation API.


#### Pausing on an impact

1. Open [Pocket Port](../examples/beacon-relay/pocket-port.xr), run **XRack: Open World Inspector**, then choose **Edit layout → Colliders → Dynamics**. Select `scout / body` in the tree.
2. Check **Pause on impact** and set **Threshold** to 1 N·s. Leave the Y impulse at 4.8 and click **Impulse → Run**. The preview checks every fixed step in the batch. It pauses on the first step where any pair's summed normal impulse reaches the threshold. If the selected body is outside the strongest pair, the inspector selects that pair's receiver.
3. Under **Solid contacts**, click a point to highlight it in the map and scene. P is the position in scene coordinates and n is the normal toward the selected body. Hover over a point to read its impulse vector. Coral arrows have a fixed length to show direction. The numeric readout gives the magnitude. A normal pointing along the view axis may project to a dot.
4. Click `dock / deck` in the contacts row. The same points now show the opposite normals. Click **Step** to inspect the following frame, or uncheck **Pause on impact** and resume. One active pair with zero points is expected when the solver has no new impulses. **Recent changes** lists observed contact transitions.

The breakpoint affects only the private simulation in Edit layout. Play follows the game's clock. **Reset** discards the simulation and reloads the current editor buffer. See [GameWorld solid contacts](controls.md#gameworld-solid-contacts).


#### Editing world placements

Open the [Pocket Port](../examples/beacon-relay/pocket-port.xr) World Inspector and click **Edit layout**. The editor mounts the selected room from its declared placements in a private preview. **Play** starts a fresh game. Switching modes discards the previous session’s in-memory game progress.

1. Pick a white marker in the map or 3D view, or choose a tree row. Selecting the cell edits the whole `power-box` placement. Choose **Room** to work on the ridge without playing through the level.
2. Drag a colored axis. The preview moves the prefab while you drag. **Snap** sets the coordinate interval and Alt temporarily disables snapping. Press Escape to cancel, or release to write one undoable source change. Numeric fields and **Apply** also work for off-screen placements.
3. Choose another prefab, enter a new ID and click **Place copy**. Move the new placement away from its starting point. The copy inherits the selected placement’s room and lifetime. **Remove** asks for a second click to delete the declaration. Check references in game logic after deleting a named object.
4. **Undo** and **Redo** operate on unsaved edits in the active file. A manual source edit clears the panel history. An imported list and computed positions remain accessible through source navigation. No editor method is saved in the game.

Use a literal `WorldPlacement` list in the window, either inline or bound directly to a root property. Keep literal IDs, prefab names and room names. A [GameWorldSpace](controls.md#gameworldspace-and-editable-placements) call such as `space.pose(-2, 0.38, 0)` links map and 3D handles. For independent poses use `GameSpawnPose` with literal `Point2D.new` and `Point3D.new` fields. The editor preserves computed fields and only replaces signed numeric arguments it can resolve.

Give the 2D map container and the `SceneView3D` unique names. Place a direct `for part in world.entities` inside each. Use the part’s composed center and position in those local coordinates. The overlay uses the rendered camera, map transforms and clipping. Ambiguous views or invisible pivots omit their handles. The placement editor supports up to 512 declarations.

**Rotate** displays angle rings around the root pivot. The 2D map edits the Z rotation. The 3D view uses the projected X, Y and Z rings. **Scale** uses square handles along the rotated local axes. Set **Snap** to 15° for rotation or 0.5 for scale. Hold Alt (Option on macOS) to bypass snapping. The numeric fields remain available when the camera sees a ring edge-on. **Reset** restores zero angles or unit scale for the current tool.

In Pocket Port, choose `power-box / cell` and rotate the battery 90° on the map. Choose **Scale** and drag the green handle outward until Y reads 2. The cell now sits left of the case in both views. **Place copy** copies the transform with the new ID. **Remove** deletes both declarations in one edit. Undo restores both.

The first edit can create the [WorldTransform](controls.md#rotating-and-scaling-a-prefab) import and the `transforms` list. Existing import aliases are reused. The language server completes transform IDs and links them to placement declarations. A computed vector stays read-only. A computed transforms list must be edited in source before removing or copying placements. The panel uses a private paused scene for drag samples. Only releasing the handle or applying numeric values updates the document.

#### Editing several placements

In **Edit layout**, select the battery and Shift-click the courier in [Pocket Port](../examples/beacon-relay/pocket-port.xr). Command-click on macOS and Ctrl-click also toggle membership. Drag a box over white markers to select the enclosed placements. Hold a modifier to extend a box selection. Each prefab counts once even when you select its children or cover both views. Use **Keep active** to return to one placement. Switching rooms clears the group.

The first selected placement is the active pivot. The coordinate fields display its values. **Move** applies the same displacement to the group. **Individual** keeps each center fixed while adding the active rotation change or multiplying by its per-axis scale ratios. **Active** rotates positions and orientations together around the active root. For **Active** scaling, drag any axis to set a uniform factor. This preserves the relative shape of a group containing differently oriented objects. **Reset each** restores the selected tool’s default on every object without moving their centers. Hold Alt to bypass snapping. Escape cancels the current drag.

Each drag sample submits a single [world batch](controls.md#batch-edits-across-placements). Release commits all placement and transform changes to one unsaved edit. If any required coordinate is computed, unavailable or outside the allowed range, the group stays unchanged. **Copy group** takes a prefix such as `squad`, creates `squad-1`, `squad-2` and so on, and selects the copies. **Remove group** needs a second click and removes matching transforms, too. Undo restores the affected records together. Groups support up to 512 selected declarations within the placement editor’s list limit.

#### Editing prefab hierarchies

In **XRack: Open World Inspector**, enter **Edit layout** and check **Edit shared prefab**. The panel shows the target library and the number of placements of that prefab in the current world. An edit applies to every use of that definition, including uses in other scenes. For a computed placement list with a literal prefab library, choose **Edit prefab** to edit only the shared hierarchy.

1. In [Pocket Port](../examples/beacon-relay/pocket-port.xr), select `power-box / cell`. Drag the cell onto `arm`, or select **arm** under **New parent** and click **Reparent**. The tree displays the arm above the cell even though it appears later in [port-kit.xr](../examples/beacon-relay/port-kit.xr).
2. **Keep world pose** recalculates the child’s local map offset, position and quaternion. **Keep local offset** changes only the parent name, so the new parent’s transform can move the child. The editor writes one unsaved edit to the defining file. It follows import aliases and checks the source text again after querying the preview.
3. Click **Undo** or **Redo** to traverse the panel’s history across the window and library. A manual edit invalidates saved offsets. To change just the running instance, use the game’s **Link cell** button or the [runtime API](controls.md#reparenting-prefab-parts).

The first part stays the root. Only mounted parts in the same placement can be linked. Cross-instance drops, cycles and expired handles are rejected. Keep the parent a string literal. To preserve world pose, use a literal `GameSpawnPose` with numeric `Point2D.new` and `Point3D.new` fields and either `Quaternion3D.identity()` or a numeric `Quaternion3D.new`. A computed offset can be retained with **Keep local offset**. Edit a computed parent in source.

#### Clip sequencer

Create **Prism Stage** with **XRack: Create 2D/3D Game Project…**, or open [prism-stage.xr](../examples/beacon-relay/prism-stage.xr). Run **XRack: Open Clip Sequencer** in the Command Palette. It reads [dance-library.xr](../examples/beacon-relay/dance-library.xr) through the imported component alias. The two dancers sample the same [clip sequence](controls.md#animation-clips-and-sequences) at different times.

1. Select **Spin**. At 1.75 seconds the outgoing **Vault** and incoming **Spin** each contribute 50%. The status bar shows their local times. The alternating A and B lanes make overlaps visible.
2. Drag either end to trim. Drag an incoming block to change its overlap. **Snap** rounds edits to tenths. Use **Reverse** to exchange the source endpoints, or adjust the numerical fields and click **Apply**. Escape cancels an active drag.
3. Click a library chip to append the full clip. **Earlier** and **Later** exchange adjacent takes, preserving the overlap at each timeline boundary. **Remove** clears the new first segment's overlap when needed. Invalid changes are rejected before writing.
4. **Go to source** selects the take. **Open clip** opens the library declaration. In source, type a quote after `clip:` or `channel:` for suggestions. **Go to Definition** lists all matching channel declarations. The editor reads unsaved versions of imported libraries. A panel change writes one unsaved transaction. An outside text edit clears the local undo history.
5. The embedded scene seeks with game clocks paused. Choose **Live Preview** or run `bazel run //examples/beacon-relay:play_prism_stage` to score. Press J or K when the jump or turn prompt appears. The default sequence is Jump, Turn, Jump.

The editor handles named sequences inside exported windows. Use a literal clip list, a root property or a direct binding to a library component's list. Use literal clip names, durations and inline segment records. Computed libraries and dynamically generated sequences remain editable in source.

#### Curve editor

Create **Sky Rings** in **XRack: Create 2D/3D Game Project…**, or open [sky-rings.xr](../examples/beacon-relay/sky-rings.xr). Run **XRack: Open Curve Editor**. The panel shows numerical tracks sharing an [AnimationTimeline](controls.md#animationtimeline-floattrack-and-floatmixer), event flags, component mixers and the actual scene rendered from the current document.

1. Select **lift** and click the point at 1 s. The base value is 1.1. The **Wind** layer adds half of 0.5, so the mixer reports 1.35. Slide its weight to zero to compare the raw motion. **Isolate** only hides the other lines in the chart.
2. Drag a point to change its time and value, or drag either tangent circle on a cubic segment. The tangent preview samples inside that interval so the motion change is visible. **Snap** rounds dragged values and times to tenths. Press Escape to cancel. Release writes a single transaction into the unsaved source.
3. Scrub between points and use **+ Key**. The editor preserves the segment shape. It splits smooth and cubic spans using the sampled value and derivative. Two adjacent smooth subsegments would otherwise add a pause. Use **Apply** to edit exact values or switch interpolation mode.
4. Drag an event flag, edit its name, or choose **+ Cue**. **Go to source** locates the selected row. **Undo** and **Redo** cover panel edits. Editing text outside the panel clears this history. The game clock stays paused and seeking never fires cues.
5. Use **Live Preview** to play. Click **Fly** and press C or **Catch** as the runner passes through each ring. **Step 0.25 s** allows manual play. The dotted strip shows the base flight path, the white dot follows the mixed position and the rings use the same coordinates for scoring.

Use named clocks and tracks in the same exported window, with a direct binding such as `time <- flight.time`. Each editor group supports up to 64 tracks and mixers and each inline list supports up to 512 records. Numeric key times identify editable rows. Dynamic lists can still supply live values. Edit computed fields and expressions containing internal comments in source. Mixers are displayed for the entire component. Only the selected clock is scrubbed.

#### IK Timeline

Choose **Crane Loop** in **XRack: Create 2D/3D Game Project…** or open [crane-loop.xr](../examples/relay-outpost/crane-loop.xr). Run **XRack: Open IK Timeline**. The panel uses the current unsaved document, compiles an isolated copy with the bundled interpreter and pauses its game clocks. Dragging and playback use the same [IK tracks](controls.md#iktrack2d-and-iktrack3d) as the application. Seeking all named tracks in the selected component keeps the views aligned without firing events.

1. Select a track and a diamond. Drag **Target** in logical pixels for a 2D chain. For 3D choose **Front**, **Top** or **Side** to change two coordinates and keep the third fixed. Drag **Pole** to change the elbow bend. The dotted circle shows the reachable cross section in the current plane. **Clamped** shows the distance between the requested position and the solved endpoint.
2. Scroll over the pose to zoom, use **Fit** to recenter, and enable **Snap** for whole logical pixels or 0.05 world units. Release to write one unsaved edit. Press Escape before release to cancel. **Undo** and **Redo** step through panel edits. A separate text edit clears that history.
3. Drag a diamond to change its time between neighbors, or enter an exact time in seconds. The first key stays at zero. Choose an outgoing curve and type an event name. Use **Apply** to update literals or **Go to source** to locate the declaration.
4. Seek between two keys and click **+ Key** to capture the current sample. The new key starts a linear interval and has an empty event name. Inserting a key can change the surrounding interpolation. **+ Extend** appends half a second after the last key.
5. Use **Live Preview** to play the game with events enabled. In Crane Loop click **Play**, then **Grab cargo** when the arm reaches the right pad. Successful delivery to the left pad scores a point. The native target is `//examples/relay-outpost:play_crane_loop`.

Use named `IKTrack2D` or `IKTrack3D` controllers inside an exported window. Inline lists of up to 512 typed keys with numeric times are editable. The panel also inspects [TwoBoneIK2D and TwoBoneIK3D](controls.md#twoboneik2d-and-twoboneik3d) without a timeline. Direct point constructors and one level of literal `root.property` indirection are supported. Computed targets, fields containing comments and dynamically built lists remain editable in source.

#### Animation graph editor

Create **Animation Relay** with **XRack: Create 2D/3D Game Project…** or open [animation-relay.xr](../examples/relay-outpost/animation-relay.xr). Run **XRack: Open Animation Graph** in the Command Palette. In files with several graphs the editor opens the one under the cursor.

1. Select **Run scene**. In the embedded window click **Start**, **Move**, **Strike**, then **Hit**. Advance four times with **Step 0.25 s**. The active state and the winning transition turn green. The graph returns to `moving` through the `Finished` transition guarded by `root.moving`. Use **Follow edge** and **Go to source** to inspect that rule. The last eight observed requests are selectable.
2. Select the `move` edge, set **Enabled** to **False**, then choose **Apply**. Editing restarts the embedded interpreter with your unsaved source. Click **Start** and **Move** again. Both players remain idle. Use **Undo** to restore the link. The panel clears its history after an outside edit.
3. Use **+ State** to create a state. Drag a node to arrange the view, or drag its circular port onto a destination to draft a link. Pick **Signal** or **Finished** and click **Add link**. **Any state** represents an empty `from`. Layout changes stay in the panel. The source keeps its original row order, including priority tie breakers.
4. Renaming a state also updates literal endpoints and direct `start` and `named` calls for this graph. Review computed IDs, arbitrary string comparisons and host calls separately. Referenced states are protected from deletion. In source, type a quote in `start`, `named`, `signal`, `from` or `to` for suggestions. **Go to Definition** opens the corresponding declarations.

Use inline `states` and `transitions` lists with literal IDs and endpoints. Each accepts up to 512 records. Dynamic or annotated fields marked **ƒ** remain editable in source. Dashed lines indicate computed guards. The panel observes the cached row indices of a named [GameAnimationGraph](controls.md#shared-animation-graphs-for-2d-and-3d) in an exported window. It samples after rendered frames, so several transitions inside one callback can appear as a single step. The embedded scene handles clicks. Use **Live Preview** for keyboard, gamepad and the full simulation controls.

#### Visual joint mapping and clip playback

Open a local `.xr` with an inline [AnimationRetarget3D](controls.md#retargeting-animation-between-gltf-skeletons) map. Run **XRack: Open Joint Map** from the Command Palette or the editor title menu. The controller selector follows the active declaration when opening a file with multiple maps.

1. Select a source clip. Press play or drag the time slider. Drag across either model to orbit both cameras. **Mix** changes the preview transfer weight. **Bones** toggles the projected joint guides. These controls are local to the panel.
2. Select a source joint in the left hierarchy or on the model. Its partner and the connection appear highlighted. Search matches either side and keeps a matching partner visible. Use the lists for overlapping joints.
3. Choose a free destination, set **Translation scale** and select **Link** or **Apply**. Zero preserves the destination bind offset. **Unlink** removes a pair. **Match names** pairs unused unique transform names in one edit. The editor checks duplicate targets and incompatible ancestry before applying changes.
4. **Go to source** selects the declaration. Each action edits the unsaved document in one transaction. Use **Undo** and **Redo** in the panel to step through mapping edits. Changing the text outside the panel clears this history to protect your changes. Switch to **Live Preview** to see the map with application bindings.

The panel uses local glTF or GLB metadata and the bundled interpreter. Each side supports up to 512 scene nodes. For editing, use an imported `JointMap3D` record type and literal selectors and translation scales inside `mapping: [...]`. The panel leaves computed lists and dynamic fields alone. It can resolve a constant identity, quaternion or axis-angle alignment directly or via a component property. With a dynamic alignment it shows a warning and uses the identity rotation for inspection. The clip inspector samples source animation directly, independent of the application's game clock and custom layers.

Choose **Pose Echo** in **XRack: Create 2D/3D Game Project…**. The fox has no embedded clips. In free play use 1–4 for the four moves and **Transfer** to cycle the weight. Select **Challenge**, watch Scout, then repeat the sequence with Amber. With **Keep Game** enabled, pause on a move and edit a mapping.

Inside an inline [retargeting map](controls.md#retargeting-animation-between-gltf-skeletons), `source-node` and `target-node` complete against different meshes. Already mapped nodes are filtered out, including alternative paths and source indices. The editor warns on unresolved or duplicate literal selectors and incompatible mapped ancestors when local metadata is available. Dynamically computed maps are checked during playback.

Choose **Step Deck** in **XRack: Create 2D/3D Game Project…**. Follow the prompt to raise or lower pads A and B and tilt the bases. Hop to confirm each matching position. Keyboard shortcuts are A and D for the two pads, T to tilt and Space to hop. Toggle **Joints** to inspect hip, knee and ankle positions or switch off IK to compare sole gaps. Pause and step through a landing, then enable **Keep Game** to preserve the current movement while editing.

Inside [foot IK](controls.md#foot-ik-for-animated-2d-and-3d-skeletons) components, selecting an upper joint narrows the lower-joint candidates to direct children. The foot selector uses the chosen lower joint. The 3D selectors read glTF node metadata. The 2D selectors follow `animated` to a local skeleton or through a single imported component that exposes its inline skeleton. Go to Definition opens the matching 2D bone, including edits in unsaved files.

Choose **Twin Run** in **XRack: Create 2D/3D Game Project…**. Press **Auto run**, then **Jump** at each orange barrier. You can also tap either track, use A/D or the arrow keys to steer and press Space to jump. Hold Shift or toggle **Sprint** for a higher top speed. Both runners must reach the mint gate within 600 simulation ticks at 60 Hz.

Press **Wave** or E near a hurdle to light an optional beacon. Open `runner-rig.xr` beside `twin-run.xr`. Inside `rig.joint("…")`, `rig.index-of("…")` and `root-bone`, completion and Go to Definition use the inline bone list of that skeleton. In `AnimationLayer3D`, `root-node` can select a nested joint, while the locomotion root must be top-level. See [one action across 2D and 3D](controls.md#one-action-across-2d-and-3d).

Choose **Follow** to see the skinned runner close up, then **Full track** to return. The overlay shows the target clip, blend progress, gait phase and number of contributing layers. While pushing into a barrier, the runner braces and gait phase stops. Press **Stop** to let the pose settle into idle. The [character animator](controls.md#skinned-characters-and-collision-aware-root-motion) samples the bundled `courier.gltf`. Inside the animator's `rising` or `landing` strings, use completion to select a clip from that mesh. For `node`, suggestions are limited to top-level nodes.

In **Live Preview**, pause in the air and compare `flat-height`, `depth-height`, `flat-steps` and `depth-steps`. Enable **Keep Game** before editing the title. The template replays its bounded input tape from the start so that the two solvers reconstruct their own velocity, contacts and stride. Editing a collider or movement parameter changes the result of that replay. Run `twin-run.xrtest` to check the [character motor](controls.md#character-movement-and-animation-in-2d-and-3d) on both tracks.

Choose **Orbit Yard** in **XRack: Create 2D/3D Game Project…**. The pivot, elbow and gripper are [parented entities](controls.md#parent-and-child-entities). Tap a joint directly in either view or use the controls at the bottom. Turn the blue pivot to rotate the whole rig. Tap the purple elbow to bend or straighten it. When the gripper is aligned, tap it to pick up the orange crate or deliver it to the mint pad.

Click **Show colliders** to see the shapes sent to the solver. After aligning the gripper with the pad, choose **Pause clocks** and **Deliver**. Step eight times. The inspector should show `falling` true, `controlled` false and a negative `speed-y`. Edit the title with **Keep game** enabled or move back and forward in the timeline. The height and speed should return to the same values at the same tick. Step four more times to complete delivery. See [driving a physics hierarchy](controls.md#driving-a-physics-hierarchy).

For the first delivery, press **Bend arm**, **Pick up**, **Base +90°** twice and **Deliver**. Wait for each animation to finish. Watch `links` change from 2 to 3 while the gripper holds the crate. Enable **Keep game**, pause the clocks and press **Base +90°** during transport. Advance five ticks. Edit the title without saving or save and reopen the game checkpoint. Both views should resume from the same pose. [Run all three deliveries](../examples/beacon-relay/orbit-yard.xrtest) with **XRack: Run UI Test**.

Choose **Prism Link** in **XRack: Create 2D/3D Game Project…** to play a shared 2D and 3D board. Select the turquoise cube at the top left in 3D, then its twin at the bottom right of the 2D map. Tap a single selected piece again to deselect it. Each pair takes 12 game ticks to leave the board. The next stage uses the same six slots.

Select one prism to mount an Arc, Sun or Nova badge and the corresponding 3D highlight. Deselect to unload both. Use **Go to Definition** on `ArcFocus` or `SunBadge`. The editor completes `unloaded` for both loader types. Watch `focus-loads`, `focus-unloads`, `badge-loads` and `badge-unloads` to track mount changes separately from gameplay score. Fresh instances have fresh event counters.

The project contains a main scene, [prism-pieces.xr](../examples/beacon-relay/prism-pieces.xr) with the two component definitions and a playthrough. Follow `PrismPiece` or `PrismTile` with **Go to Definition**. Both components use the same live handles. Tap a tile twice and watch `last-taps` change. The counter belongs to that tile, so a new occupant of the same slot starts over.

To inspect the transition, choose **Keep game**, **Pause clocks** and **Record history** before making the pair. Step five times. The two queued pieces remain visible. Edit the title, then step back and forward. Watch `collected` and choose **Next change** to see the pair leave together at tick 12. Run [prism-link.xrtest](../examples/beacon-relay/prism-link.xrtest) with **XRack: Run UI Test** for the full three-stage playthrough. [Object pool reference](controls.md#shared-2d-and-3d-object-pool)

Choose **Switchline** in **XRack: Create 2D/3D Game Project…** for a standalone dispatch puzzle. Click **Next slot** once with a level crossing. Reset, choose **Raise bridge** and try the first slot again. Compare `waits` and the three positions. Click the siding on the map or deck to close its gate. A reserved siding stays open until the trains clear it. Switch direction mid-slot with **Reverse** to watch `pending` and `commits`. Open `switchline.xrtest` and run **XRack: Run UI Test** for the complete playthrough. [Scheduling guide](controls.md#coordinated-3d-traffic)

To check a mid-slot save, open **Switchline**, turn on **Keep game** and **Pause clocks**, and click **Dispatch**. Watch `reserved` with **Next change**. The gold train starts entering the siding. Click **Reverse**, check that `pending` is true, then edit the title without saving. The preview keeps the bridge, gate, train positions and queued destinations. Step through the boundary to see the order take effect once. **Save Game…** and **Open Game Save…** also work across sessions. If a new map cannot honor the reservation, the preview keeps the previous running game.

Choose **Passing Bay** in **XRack: Create 2D/3D Game Project…** to try the same workflow on a tile map. Press **Run** and **Send back** during a move. The couriers finish their current slot before turning around. [Saving cooperative traffic](controls.md#saving-cooperative-traffic)

Open [Lane Shift](../examples/relay-outpost/lane-shift.xr) to test dynamic navigation. Press **Launch** and switch either gate on the deck or map. With **Pause clocks** enabled, select `diversions` and click **Next change** to stop on a local avoidance step. Watch `revision`, `plans` and `waiting` as you close both lanes and reopen one. **Keep game** preserves the courier positions, gates and trip statistics while recomputing the route from the edited deck. Use Go to Definition on `grid.ground-route` to inspect the shared map. [Navigation guide](controls.md#live-collision-grids-and-crowd-routes)

Open [Stride Run](../examples/relay-outpost/stride-run.xr) to move the same character on a 3D deck and a 2D map. Enable **Keep game** and **Pause clocks**, then click the third beacon on the map. Select `waypoints` and press **Next change** to stop at the first turn around the crates. The count drops from three to two. Edit the title while paused. The remaining turns, phase, footfalls and score survive a compatible reload. Click the first beacon in the 3D view to redirect the character. An invalid tap during movement keeps the current route. A tap on a crate while idle sets `blocked`. The editor offers completion, signature help and definition navigation for `grid.plan`. Clip completion follows `AnimationBlendSpaceMotion3D.step` back to the matching blend space. [Root motion guide](controls.md#animationblendspacemotion3d)

Open [Vector Stride](../examples/relay-outpost/vector-stride.xr) to test directional animation. Drag the pad or use WASD and watch the 2D atlas and 3D rig share one cycle. Enable **Keep game** to retain the chosen direction, phase, contact count and playback state across edits. **Pause clocks** and **Next change** on `contacts` stop at a footfall. In a blend point inside `gait.configure([...], ...)`, type a quote in `clip` to see the glTF clips from the pose adapter bound to `gait.sample`. The editor requires one unambiguous mesh path. It also understands imported aliases and the one-axis root motion adapter.

Open [Animation Relay](../examples/relay-outpost/animation-relay.xr) in Live Preview and select **BlendSpaceRelay**. Drag **Speed** to blend between adjacent clips on the 3D model. The 2D sprite follows the dominant clip at the same phase. Choose **Pause** to scrub **Phase** and inspect both poses together. Use **Step 0.25 s** to cross a contact marker and observe the shared contact counter. [AnimationBlendSpace1D](controls.md#animationblendspace1d)

In the same [Animation Relay file](../examples/relay-outpost/animation-relay.xr), choose **RootMotionRelay** to drive a 2D tile character and a 3D capsule with motion extracted from a glTF clip. Use **Play** or **Step 0.25 s** to approach the wall. Adjust **Gait** to mix walk and run. Use **Turn 90°** and step the clip to redirect both actors toward the rail. The requested motion and each actor's actual position appear in the preview. [AnimationBlendRootMotion3D](controls.md#animationblendrootmotion3d)

Open [IK Relay](../examples/relay-outpost/ik-relay.xr) and choose **XRack: Open Live Preview**. Drag the target in the 2D pane and use **Flip bend** to change the elbow side. **Depth** moves the 3D target out of the plane. Both arms preserve their bone lengths when the target is out of reach. [Two-bone IK](controls.md#twoboneik2d-and-twoboneik3d)

Open [Foot Plant Relay](../examples/relay-outpost/foot-plant-relay.xr) to see both IK legs maintain a contact on a translating and tilting platform. **Shift actor** moves the animation target. **Remove deck** releases the saved contact, and **Lift → Plant** finds the floor below. [Foot planting](controls.md#footplant2d-and-footplant3d)

Open [Biped Gait Relay](../examples/relay-outpost/biped-gait-relay.xr) and use **Walk** to watch the legs place alternate steps across the raised deck. **Stop** plants the free foot beneath the actor, and **Direction** reverses the walk. [Biped gait](controls.md#bipedgait2d-and-bipedgait3d)

Open [Character Gait Relay](../examples/relay-outpost/character-gait-relay.xr) for collision-driven gait. Walk up the low step, keep walking into the taller wall and jump in place. The status shows when the tile and capsule characters are walking, planted or airborne. [Character gait](controls.md#charactergait2d-and-charactergait3d)

Open [Platform Carry Relay](../examples/relay-outpost/platform-carry-relay.xr) and choose **Raise deck** to ride while planted. **Walk right** advances the gait relative to the moving platform. [Character gait and platform displacement](controls.md#charactergait2d-and-charactergait3d)

Open [Input Relay's contact replay](../examples/beacon-relay/input-relay.xrtest) or [the 3D orbit replay](../examples/puzzle3d/orbit.xrtest) and run **XRack: Run UI Test**. The editor completes pointer phases and device types in `.xrtest` files. [Pointer replay steps](testing/README.md#declarative-ui-tests)

### Check a replay and branch from the same tick

Open [Switchline's test](../examples/relay-outpost/switchline.xrtest) and run **XRack: Run UI Test**. It advances 53 ticks, saves `siding` while the bay is reserved, checks the arrival twice and tries a reversal from the same save. [Passing Bay](../examples/beacon-relay/passing-bay.xrtest) also checks the result of closing the bay during a move.

Inside the `name` string of an `expect_checkpoint` or `restore_checkpoint` step, use **Trigger Suggest** to see earlier saves and **Go to Definition** to jump to the original `checkpoint`. The editor marks duplicate names and references to missing or later steps. For a test written in `.xr`, inherit `UiTestCase` from `xrack/ui/test_case.xr` for callback completion and signature help. See [replay steps and save semantics](testing/README.md#replay-a-game-from-a-checkpoint).

### Create a project

Run **XRack: Create Project…** to use the [same templates](../templates/) as
`xrack new` and Studio. Select a starter, a parent directory and a new folder
name. VS Code opens the entry file and starts Live Preview for `.xr` entries.
For Empty, Patrol and Arena, open the generated directory in Studio.

### Start a 2D/3D game project

Run **XRack: Create 2D/3D Game Project…**. Choose **Lane Shift** for a standalone preview and UI test with no Cargo setup. For the Cargo starter choose **Switchyard**, select a parent folder and name the project. VS Code creates a Switchyard project and opens its playable preview. Collect the energy cells, reach the exit and continue to the next level. Use WASD, the arrow keys, or the on-screen buttons.

Open `ui/dock.xrstage` or `ui/ridge.xrstage` with **XRack: Open Stage Grid** to edit the levels. Open `switchyard.xrtest` and choose **XRack: Run UI Test** to replay the full two-level scenario. The editor shows JSON completions for test steps, including `key_event`, `pointer_event`, `gamepad` and `advance_frames`. Run `cargo run` in the new project to build the same `.xr` game as a native app and play with a keyboard, gamepad or the on-screen buttons. [Switchyard template](../templates/switchyard) · [Declarative UI tests](testing/README.md#declarative-ui-tests)

The two Switchyard stages link to the actual game. A valid edit keeps the rover's location, move count and collected pickups. A wall on the rover or a pickup reachable only through the locked exit rejects the draft. Undo the edit in the `.xrstage` editor to resume testing with the previous terrain.

The docked and floating asset workbenches follow the selected viewport ray
setting. During FK and IK editing, the pose preview uses fixed multisample
raster lighting so a saved key can be compared pixel for pixel with the drag.
Leaving pose editing restores the selected lighting. This does not change
the main scene viewport, Play or an exported game.

### Edit 2D art and effects in XRack Atelier

[Build and run Breakwater](game-art-effects.md) to see an exported rig,
terrain and graph working together in a native game. For a full side-scrolling
example, [play Tidelight](../examples/tidelight/README.md) on desktop
or WebGPU. Its graph imports a sibling module through the same resolver.

Choose **2D & VFX Atelier** in the Studio project center or its Resources
tab. It opens a separate window using Studio's current display language.
The Resources tab can also create an effect graph, layered sprite, tile
world or 2D stage. **Open resource** accepts layered image sources and Tiled maps.

Run the domain editor directly, or use the same commands after
`xrack-studio atelier`. The first launch opens a procedural ribbon effect.
The examples are ordinary editable documents. The application generates
their initial art locally.

```sh
bazel run //crates/xrack-game-editor:xrack-atelier
bazel run //crates/xrack-game-editor:xrack-studio -- atelier --sample skin
bazel run //crates/xrack-game-editor:xrack-atelier -- --sample map
```

Use **Open** for a graph, layered image, sprite project, Tiled map, water
recipe or [2D stage](stage2d.md). Studio routes `.xrvfx`, `.xrsprite`,
`.xrworld`, `.xrwater`, `.xrstage` and `.xrskill` to the same application.
Use `--locale zh-CN` on the Atelier command to select simplified Chinese at
startup, or switch the interface language in the top bar.
**Save** writes editable work. **Export** writes the runtime index and its
referenced files. Always ship the index and its pages or chunks together.
Use absolute paths for command-line inputs and outputs with `bazel run`.

#### Assemble a stage

Choose **Stage**. Drag files onto the canvas or use **Add asset**. Move an
actor with the pointer. Choose a skill and click empty space to set its
target. Select an event in the timeline to jump to its first visible
frame. Drag it horizontally to retime the shared event. The first
inspector section applies to this instance. The shared timeline and
bindings affect other users of the skill. **Inspect** shows the live
input readings and asset dependencies. See [Stage and skill assets](stage2d.md)
for editable templates, takes, profiles and export.

#### Graph and particle inspection

Choose an emitter stage on the left. Use **Find a node** to filter the
palette before **Insert**. Drag a title to move a node or drag its outlet
onto an input.
You can also click the outlet and then the destination. Click a connected
input with no armed output to release the wire. The compiler prevents cycles,
invalid attribute writes and references to missing nodes. A failed transaction
leaves the last usable program intact.

* Select an emitter to suggest its incoming event. The event name and
  arrows on the canvas cycle external inputs. Click a point or choose
  **Trigger**. **Event links** also exposes preview velocity, contact
  normal, impact strength and typed payload fields. These values enter
  the timeline journal. Save a simulation recording to replay the inputs.
* Use **Event links** to connect an emitter or game input to another emitter.
  Select the signal, number of children, inherited lanes, tint and velocity.
  The next fixed step consumes the previous step's events.
* Use **Subgraph** on an expression to extract private dependencies and expose
  incoming sockets. Reusable value graphs can have up to three named inputs.
  Effect groups can also write particle state. The compiler inlines both.
* Select a curve to drag its keys. X, Y, Z and W choose one component of the
  four-channel curve. Edit slopes per unit of key time, or enable hold for a
  stepped segment. A missing slope follows the line between neighboring keys.
* Choose **Flow field** on an emitter to insert a force sampler or edit its
  existing grid. Drag in the view to set a vector. Click to erase. Adjust
  radius and acceleration in the inspector. The graph stores the field.
* Use **Inspect** and enter a particle slot. The read-only rows show the
  committed renderer tick, state, custom attributes and event count.
  CPU reference values and node traces follow. A numerical difference
  appears only when both recorded ticks match. **Break on impact** pauses
  after a collision. Scrub backward to compare the particle state.
* **Canvas** and **World** share one simulation. The host advances a single
  playhead even when several views draw the same registration.


Use **Multi** to collect a selection and **Duplicate** to copy it.
Assign a group and a note in the inspector. **Select set** restores a
group selection. Use **Save module** to publish `.xrvfxlib`. Save the
consumer graph first, then use **Link asset** to reference the module
relative to the graph. **Library** opens the imports, presets, template
instances, expression signatures and data tables. An instance entry
takes the form `module/emitter=name`. A failed link or type check leaves
the last valid graph available.

A named simulation pass runs after its selected stage and can specify
dependencies and an iteration count. Keep dependencies within one stage.
Formula arguments use `a`, `b` and `c` in declared order. The compiler
checks each postfix expression before lowering it.
In **Library**, set **Preview pixels per unit** to frame the emitter.
Canvas effects start at one logical pixel per unit and point down in Y.
World effects use a Y-up plane. The flow brush, click position and baked
image share this projection. The scale only changes the preview and bake. See the
[effect module tests](../crates/xrack-game-editor/src/atelier/tests.rs)
and [shader parity tests](../crates/xrack/effects_gpu_test.rs).

Choose **Inspect**, then **Particle table**. Choose the start slot and
attribute column. **Compare with this frame** pins the CPU reference row
set so later edits and simulation steps show changed slots. Use
**Single slot** for the GPU observation, comparison and node trace.
Read the committed tick beside the GPU values when comparing frames.

`.xrvfx` stores the domain graph. Its `.layout` sidecar holds node positions,
groups and annotations separately. Reorganizing the graph preserves the
simulation and bake identities.
Open an `.xreffect` to convert its emitter layers to an editable graph. Choose
a new `.xrvfx` filename when saving. Textures and mesh references resolve
relative to the graph directory. **Reload art** replaces resolved textures
and meshes without changing the playhead or discarding graph edits. A failed
import keeps the last valid preview. Live flipbook installation checks the
graph, image pixels and mesh attributes, including changes at the same path.

#### Layered sprites and terrain

In **Rig & shape**, select the state controller and choose **8 directions**
to lay out a center and eight movement samples. Drag an existing point to
move it and change its clip in the inspector. Drag an empty part of the
plot to sample the motion. Preview inputs are recorded at the current
tick and replayed on a backward seek. The reference clip synchronizes
the phase and contact cues. An independent action can start at the
selected joint. Set transition priority, duration, easing and interruption
policy on the source state. Combined conditions support `All` and `Any`.

For cutout art, choose **Material** and select `Alpha` as the shadow
source. To draw a separate shape choose **Draw shadow**, click its
vertices and choose **Apply outline**. **Reset outline** restores the
mesh boundary. Each material edit can be undone.

Select **Rig & shape**. Use **Bind grid** for a regular deformable mesh or
**Bind alpha** to follow visible texels. Select a joint below the view, lock
influences to protect them, then paint or erase weights. **Sculpt** changes
the selected morph. Turn off motion to edit the rest pose. A drag is one
undo operation. Use **Reimport** after changing the source image. Native
layer IDs take precedence over hierarchical names and sibling order.
Resizing rescales bind geometry, sockets and morph offsets while preserving
weights. A renamed layer without a persistent ID may need reassignment.

Select **Pose keys** and pick a joint card under the viewport. Drag
around the joint to rotate it or edit the angle in degrees, local offset
in pixels and scale. The editor commits one key for the full drag.
Use **Add key** to hold the current pose at a tick. **Remove key** deletes
the selected joint key. Gold diamonds mark joint keys and violet diamonds
mark morph keys. Click a diamond to seek. **Onion skin** shows neighboring
poses without adding them to the exported sprite. Zoom and pan adjust the
view independently of the bind pose.

Use **New clip** to add an action, edit the name and switch clips through
**Select clip**. Change the duration in milliseconds to retime keys.
Choose `Linear`, `Smooth` or `Hold` for the segment following a key. Select
a sculpted morph and type a weight at the playhead to animate it. Clear
the value to remove its key. With the same skeleton, switching between
grid and alpha meshes projects existing weights and morphs onto the new
surface. Newly exposed areas receive automatic weights.

Select the body layer and use **Fit accessories** to create a wardrobe
from the other layers. Choose **Next outfit** or edit **Outfit** to
switch looks. The named slot binds the accessory socket to the selected
joint. Save the recipe to retain the editable variants and export
`.xratlas` to use them with `Mounted::play`.

Use **Draw root** or **Draw child** to add a joint by dragging from
base to tip. **Mirror branch** copies the branch and its tracks.
**Remove tip** transfers weights to its parent. **Local rebind** updates
influences in the brush area. **Smooth weights** respects locked joints.
Select a child and drag **IK target** to place a goal. Set the solver
to `Limb`, `Fabrik` or `Ccd`, then adjust chain length, weight and pole.
**Spring** adds secondary motion. Load compatible joint tracks from
another sprite project with **Load motion from .xrsprite**.

Choose **State graph** to create states from clips. Edit the entry,
parameters, blend points and transition gates in the inspector. Choose
**Event track** to add a sound, effect, hit window, foot contact or
game signal at the playhead. Keep cue names consistent with the game.

Use **Material** to set normal, opacity, emissive and packed surface PNGs
for the selected cel. For packed images the red, green, blue and alpha
channels store occlusion, roughness, metalness and height respectively.
Set the parallax shift in source pixels. Use **Shared .xrm2d** to reference
a saved surface. Editing a referenced setting makes a local copy for this
layer. Export the edited surface with `--material` to reuse it elsewhere.

The importer accepts PNG, RGB or grayscale 8/16-bit PSD and PSB raster
layers, and RGBA, grayscale or indexed Aseprite image cels. Aseprite frame
times, linked cels, tags and slice pivots are retained. The importer
rasterizes embedded Aseprite tilemaps with empty cells, X/Y flips and
square-tile transposition. Embed linked tilesets. Supported artistic blend
modes survive cooking. Check import warnings for rasterization needs and
differences in editable Photoshop effects, clipping or group opacity. Save the recipe as
`.xrsprite` and keep its source image beside the recipe.

Select **Tile world**. Open JSON or TMX with inline or external tilesets.
Supported layouts include orthogonal, isometric, staggered and hexagonal
maps. Use **Pan** to move the view. Stamp or clear cells, fill a connected
region and use **Fracture** on a tile with positive hit points. The
preview rebuilds blocking edges and collision distances, breaks the tile
into rigid pieces and emits a burst. **Save** produces a reopenable
`.xrworld`. It stores a catalog of independently loadable signed regions,
each 32 by 32 cells. The runtime can load a window with
`WorldIndex::window` and `WorldMap::stream`. The editor keeps a working
window of regions. Panning to another window preserves cold edits and
unchanged external pages. Save As publishes them with the active window.

**Object select** moves an existing marker or shape. Use **Region** for a
trigger rectangle, **Route** or **Polygon** for points, then **Finish path**.
**Tile object** places the selected sprite. Edit the object's visibility,
class, rotation, shape or custom data independently of tile occupancy.
The importer preserves Tiled templates and resolves references from their
own source directories. **Terrain rule** shares atlas neighborhood masks
with the game. Add spacing-based decorations to a strip from its inspector.

Choose **Copy brush** and drag over a region. The first cell is the pivot
for rotations and mirrors. Enable **Copy empty cells** before selection
to include holes that erase destination tiles. Name the new pattern in the
inspector and choose its palette card to use it again. A stroke interpolates
adjacent cells in the current grid, including across negative chunk seams.
Saving writes a `.xrworld.brushes` sidecar. Exporting a game map leaves
the authoring palette behind.

Choose **New spline** to draw a tile-backed strip. Drag from a new control
point to set its handles. Drag an existing point to move it. Choose a tile
for the border, then **Apply strip** or **Close and fill**. Choose an
existing spline in the palette to edit its points, texture period and
blocking options. A committed spline participates in visibility and physics.

Use **Place light** to select a light, drag its center or add one on
empty space. Adjust position, intensity, linear color, range, elevation,
shadow softness, channel mask and blend. Shapes accept `Point` or a
serialized setting such as
`{"Spot":{"direction":[1,0],"inner":0.22,"outer":0.8}}`.
Angles here are radians. Freeform regions, suns and projected atlas pages
use the same light inspector. Save or export the world to keep the lights.

**Live GI** renders current material values, emissive surfaces and channel
masks into a world-space grid, then propagates diffuse energy and computes
ambient occlusion. **Light bake** freezes indirect light from the selected
pose. Turn it off to resume dynamic lighting. A baked map exported with terrain
is stored in its own `.xrlight` file. The bake covers the current view.
Moving a light or changing the geometry invalidates it. Sprite bakes are
preview-only because instance transforms and animation belong to the game.

When a world already uses regions, **Light bake** and `--bake-light`
replace the viewed region. **Clear bake** removes overlapping pages
and any overlapping base bake from the document. Undo restores the
previous references. A preview lighting toggle leaves the stored bake
alone. Saving the stage to another directory copies unmodified regions.

Choose **Bake region** for one part of a streamed world. Use the inspector's
live weight to blend in the current indirect field. Editing a region
invalidates the affected light pages. Keep every referenced `.xrlight`
with the world when moving a published map.

#### Water, fracture and captured simulations

Open **Water** and choose **2D tank**, **3D reservoir** or **Shore**.
The lower diagram shows the solver sequence. Click the canvas or the
visible water or bed in the world view to add a timed impulse. Edit the
radius and strength, rewind, then play again. The 3D tank uses the middle
depth slice in its 2D view. **Show spray** marks fast-moving or foaming
particles there. A saved `.xrwater` stores the starting state, obstacles,
impulses and material. The editor reconstructs a selected tick on demand.

Use `--profile desktop`, `--profile mobile-compute` or
`--profile mobile-cpu` when authoring for a device layout. A recording
contains its profile. Supply the same layout on replay or omit the flag
to read it from the recording. Preserve the matching graph, `.xrspec`
and `.xrstate` files together. A recording with stale inputs is rejected.

#### Offline exports and deployment

```sh
xrack-atelier --sample aurora --save-as aurora.xrvfx
xrack-atelier --sample comet --inspect-slot 0 --tick 56 --snapshot trace.png
xrack-atelier --source aurora.xrvfx --tick 96 --frames 48 --stride 2 --export aurora.xratlas
xrack-atelier --source aurora.xrvfx --sheet aurora.xratlas --tick 120 --snapshot baked.png
xrack-atelier --source aurora.xrvfx --set layer/rate=42 --save-as breeze.xrvfx
xrack-atelier --source aurora.xrvfx --cache aurora.xrsim
xrack-atelier --source aurora.xrvfx --replay aurora.xrsim --tick 120 --snapshot replay.png
xrack-atelier --source art/hero.aseprite --export hero.xratlas
xrack-atelier --source maps/shore.tmj --root . --export shore.xrworld
xrack-atelier --sample map --set light-power=1.2 --bake-light --export lit.xrworld
xrack-atelier --sample skin --tick 18 --set motion-angle=6 --save-as swim.xrsprite
xrack-atelier --sample skin --set mat-roughness=0.38 --material Pearl.xrm2d --save-as Koi.xrsprite
xrack-atelier --sample map --bake-section --save-as Floodplain.xrworld
xrack-atelier --sample tank --tick 78 --save-as Tank.xrwater
xrack-atelier --sample reservoir --tick 62 --world --snapshot pool.png
xrack-atelier --sample tide --tick 42 --world --snapshot island.png
xrack-atelier --sample cascade --tick 92 --save-as Span.xrvfx --cache Span.xrsim
xrack-atelier --sample cascade --source Span.xrvfx --replay Span.xrsim --tick 92 --snapshot bridge.png
xrack-atelier --sample comet --profile mobile-compute --tick 56 --save-as Comet.xrvfx --cache Comet.xrsim
```

`--check` validates a source and prints its summary. `--snapshot` captures
the actual editor at the requested tick. Add `--world` to switch the
projection. Headless operations exit unless `--edit` is supplied. The
`comet` and `fire` samples demonstrate event routing and combustion.
`--sample fracture --world --tick 60` shows physical shards and impact
particles. A graph export contains the effect, while the example host owns
the breakable object. Pass `--sample cascade` when reopening the bridge's
effect to include its supports, detached clusters and floor. **Sheet**
plays the baked billboard in the viewport.
Return to live mode before triggering new input or inspecting particle state.

Game Cook and selected Studio asset packs expand the runtime manifest into
its referenced files. They check page, chunk and restart-point identities
before publishing. Keep referenced assets inside the project. The runtime
can load a packed flipbook with `Flipbook::load`, a sprite atlas with
`Artwork::library` and a streamed world with `WorldIndex::mount`. The loader
callback receives one asset-relative filename at a time.

The flipbook baker takes one exposure every `--stride` simulation steps
starting at `--tick`. It converts linear half-float output to straight-alpha
sRGB pages with a stored radiance range. A flipbook replays a single view.
Use live simulation for changing parameters, collision feedback and variable
camera angles. The cache instead stores sparse restart points in external
`.xrstate` files. The `.xrsim` index also carries input commands between
checkpoints. Restore a matching graph and pool layout. Changes to graph
data or compiled capacities invalidate incompatible snapshots.

### Step through .xr code

Update the XRack extension and preview host, then open the [counter](../examples/counter/counter.xr). Set a breakpoint on the increment button's `clicked` statement and run **XRack: Debug Preview**. Click the increment button in the preview. The debugger stops before the assignment, and **Variables → Cached component properties** shows the current `count`.

- **Continue** runs to the next breakpoint. **Step Over** executes the current statement and stops on the next statement in the same call or in its caller.
- **Step Into** enters an XR callback or function. **Step Out** runs to the caller's next statement. The preview redraws when the callback finishes.
- **Call Stack** navigates to XR call sites. **Locals** shows the initialized local variables and arguments in the innermost call. Inspecting a property reads its cached value and keeps the usual binding evaluation order.

Debug Preview runs the editor buffer as it existed at launch using the interpreter. Restart after editing to update source locations. Breakpoints are line-based and can stop on executable statements in callbacks and functions, including branches and loops. Use CodeLLDB for Rust host code.

### Preview 3D scenes

Opens [The puzzle scene.](../examples/puzzle3d/puzzle.xr) and starts a real-time preview, drags around, spins, clicks on the object. Runs the repository task **XRack: Play 3D Puzzle** to activate the original window and to modify the running light and layout with **XRack: Sync Editor to Running App**. [Example statement for puzzle resolution](../examples/puzzle3d/README.md)

In the [Pilot Driving Simulation](../examples/driving_sim/driving_sim.xr) interpreter preview, click on the vehicle to check the hit position after point **3D Edit**. **Go to source** Jumps to the scene record in the current file. The digitization, rotation and scaling in the record can be used **Apply to source** to write to the edit buffer zone, and previews will be recast. Changes can be revoked and saved by the editor. The editable field is based on the local coordinates recorded, and the world hit point shown in the panel is the click position.

The scene edits the model sources along the viewer mouth to find the only records that can be located in the direct log list, `Scene3D.prepare` and `Scene3D.combine`. Calculates binding, inheritance values, individual examples in the list of examples and records that cannot be uniquely located by source location are shown in read-only format. Press Shift in **3D Edit** to apply the button and keep the selected item. Resumes your own clicks and drags after you exit **3D Edit**.

When the main preview window of the same component is refreshed with the source code, the scene tree restores the only matching node by naming the viewer, node level, and set key, and rereads the selection box and edits the font volume. The same object can continue to be edited after repositioning. The selected item is removed if it is deleted, renamed or encountered with an undistinguished copy of the same name.

Select an object with a visible `x`, `y` or `z` value to drag the corresponding horizontal axis in the image. The axis is projected by the parent node coordinates, and the rotation, scaling and mirroring of the parent node affect the direction and distance of the drag. Updates the locator markers and values when dragging, and releases the last time to write the source code and redraw the object. Enter the values that are available when the sights and axes overlap. Edit mode will suspend the preview automatic frame advance and continue when you exit.

In [Cross-Colour Example](../examples/puzzle3d/section_styles.xr), click on a seal after opening **3D Edit** and the panel will switch to the corresponding section. Drag **N** handles can move the plane along the world space law line and then write back only the coordinates that need to be changed `Point3D.new(...)`. You can also enter `offset`, write with **Apply to source**. You can enter a value when the sight overlaps with the method.

Edits the list of direct records `section-point` supported by single plane, as well as the list of direct records `section-planes` and the list quoted through `root`. Point and method vectors are editable when they are written into a text volume and match the current preview frame. Calculates that the bound and run-through plane is shown in read-only format and can still be used **Go to source** for positioning statements.

Declaration `SectionPlane3D` has its own node in the tree of the scene. Click on its closed mouth to select the section node, jump to the statement, or edit the text of the node with a normal 3D position control.

When enabled **3D Edit**, **3D scene tree** lists the 3D levels that are ready by viewport. Expand parent node to select the model, camera, light, probe and `Item2D` directly. The image dot will mark the corresponding node in the tree. The selected branch, instance or `Item2D` shows the screen box in the current preview frame. The box follows the camera, layer, section, and tailor rectangles that you enter and moves peacefully with the preview. When you select a node or instance with geometry in the tree, the dot **Frame selected** can place it in the current view, even if it was previously outside the image. **Reset camera** Restores the statement perspective of the preview window. Starts **Navigate** after the diagram, drags around the target, holds down Shift drags horizontally, wheel pushes the camera. Alt + Wheel still controls the scaling of preview images. These two operations change the camera status of the preview window only. A visible hidden declaration node is displayed in a weakened style, which can still view properties and jump to the source code. The node of the imported component can jump to the definition file. Opens the definition file and rechecks it so you can edit the 3D node volume of a declaration that can be uniquely located at the source position and edits the writing of the definition file. The bound field will indicate the source, and the modem path will be based on the definition document.

The `Loader3D` mounted `CollisionShape3D` will be listed under its own parent node. When multiple mounts use the same name, the dots keep their respective parent scenes and jump to the corresponding statement. The mounted component defined in the same `.xr` file can be directly located. Opens the definition file when you cross a file, rechecks the amount of words you can edit `size: Vector3D.new(...)`, and previews will read unsaved changes in the definition file. Size changes are written in the shared statement, which is updated with the mount of the statement. The Collision Body Properties bar shows local position, dimensions, four-digits and declared visible state.

Select the currently available `Camera3D` and click **View through camera** in the field view tree to see its stated attitude and lens parameters directly. The mouth is drawn and ticked through selected lenses for the time being, and is suitable for the examination of orthotics, dichotomys and custom lenses. Apply the set lens and capture images to temporarily give way to the direct view. At this point, you can still select objects using **Frame selected** the current lens. Point **Reset camera** restores the applied visualization settings. The whole process is left in the preview window. [Example of famous lens](../examples/puzzle3d/named_camera_fit.xr)

At the midpoint **3D Edit** **Measure** can be measured directly on the existing scene. Click on the pickable surface in turn, the preview displays the path with the tags and lines, and shows the last part of the toolbar with the cumulative straight line distance, using the world unit of the scene. Starting with the third point, the toolbar will also display the space angle for the last three points and draw an arc at the middle point. Common lines are still readable angles. Starts a new measurement with **Undo point** removes the end point, or point **Clear points**. The same view is used for one measurement, and the camera, the global section and the capture cut are also used for the projection line. Toggle **Navigate** and continue to look around and keep the measurement point at the original world coordinates. The measurements are maintained after thermal load of the main preview window of the same component, and the fixed points follow the original world coordinates. [Normal 3D scene](../examples/puzzle3d/named_camera_fit.xr)

Tick **Follow surfaces** in **Measure** and then the point will follow the triangle of the command. When the model moves, rotates, zooms or deforms a mosaic, distance and angle are updated at the current attitude. After exit **3D Edit**, you can operate or play animations, and measurement marks and links will continue to be displayed. Reset to follow the original example when using the GPU example table with a steady line key. Fixed points and follow points can be used to mix. If the target is hidden or the triangle does not match, the preview will indicate that the point is temporarily unavailable, the missing segment on both sides of the point will be suspended and the target will continue to update as it is restored. After thermal reloading, the preview is retrieved from the original triangle of the point with the viewport, nodal level and set keys. The list of examples can also be restored when the original line of identity is maintained. The point where the original surface cannot be found will be retained as not available for the time being and will continue to be followed when the surface is restored. Temporary geometry such as cut-off can be measured at fixed points. [Example scene](../examples/puzzle3d/viewport_ui_depth.xr) · [Example: Monpi](../examples/puzzle3d/model3d_deformation.xr)

Declaration `Model3D` can be selected at the preview midpoint, and either Option or Alt can be selected for its parent node. The font amount `Point3D.new`, `Vector3D.new` and `Quaternion3D.from-euler` parameters can be retrieved through the Move, Scale and Rotate handles. The handle is centred on the declared `pivot`. The Rotate displays a projection ring for the Eurax, which can be dragged around a continuous circle. Scale adjusts the projection distance along the local axis and the mirror axis maintains the original symbol. The bound weight continues to be controlled by binding, with a numerical value available for the rotating ring that projectes close to a line. Generates a revocable source editor after you release.

[Example 3D handles](../examples/puzzle3d/transform_handles.xr) Places a blue model under a parent node with mirrors and uneven scaling. Select the model to switch between Rotate or Scale, and yellow tag to mark its axis.

When you select objects that can be located in the static grid, the panel displays the resource path, as well as the extra-chain resources in the glTF/GLB list and the number of embedded pictures. **Reveal asset** Position the file in the resource manager, **Replace mesh…** selects a new GLB, glTF, OBJ or height PNG. The direct reference only replaces `@mesh-url` path, `auto-lod` and other options follow the original settings. The inherited grid is written overwrited in the selected record. The remodeling will replay the preview and remain in the buffer zone as a revocable editor. Bazel builds the assets distributed with the application and is still read from `xr_ui_library(assets = ...)`.

After attaching **Sync Editor to Running App** to the interpreter primary window, **3D scene** displays the view and model level in operation. Option-click 3D objects can select the node from the original window, and the panel shows the current model line, world position and material slots. panel selects the node, and the original window draws the projection position mark. **Go to Viewport Source** Opens the source code of the corresponding viewport to check its model binding. The line generated by the host recorder tracks the object ID, and retains the selected identity when the line is reset or temporarily disappears. When you open visual statistics, the sample follows the selected view. [Pilot recording back.](../examples/driving_sim/guide.md#replay-an-external-recording)

## 3D viewport statistics

Click on the VS Code preview toolbar **3D Stats** to see output sizes, raster sizes and sample numbers for each viewer of the frame, as well as the number of grid drawings, vertex references, particles, shadows, captures, depth pre-channels and transparent synthesis. The mouth is marked with a declaration ID or scene path. Reused textures and re-dos only display treatments will mark the respective state of the view. Panel shows CPU recording time-consuming. The device that supports the time stamp query also moves back to read the actually completed GPU channel time, showing the total number of channels and the time-consuming sum of them by mouth. GPU data have a separate frame number, which corresponds to the earlier frame. The following frame of the dynamic preview will update the data with the image, and then click **3D Stats** to close the sample.

Panel drawing calls, vertex or index references, and rendering, calculation channel numbers from the CPU side, command recording, and data when the GPU time stamp is not available. Counts cover shadows, capture and reprocessing in the viewport. When the inspection is opened, the same name and the same type of channel is combined to show the number of executions, the number of drawings and the reference at the top, and the number of distributions is calculated. A maximum of 128 channel groups are maintained for each window of view, and the excess orders are still included in the total. The panel will mark the command that may not be included in the original rendering extension. MCP `viewportStatistics.views[].commandPasses` provides the same breakdown.

The grid used for the frame ' s drawing is also listed in each view, as well as textures bound by the material and the material colourer. The grid buffer combinations and textures shared within the same view are shown only once. Grid displays the vertex, the number of bytes of index buffers and the number of drawings, the texture display format, size, number of mip layers, estimated storage bytes and bound times. (b) Retain the frame to follow the rendered visual texture; Its unredrawn grid does not enter the frame list. A maximum of 128 items are recorded for each resource, which exceeds the time mark. MCP returns the same group of data in `viewportStatistics.views[].assets`.

The panel also displays shared 3D grids, textures, retention of view and pipe caches. Resource statistics are updated in seconds with a stand-alone frame, which is immediately sampled at the end of the frame when the application request specifies the sampling serial number. Supports the backend of the partition report to show both the device stage being used and the bytes being kept.

The submission frame and the actual presentation frame show, respectively, the number of frames per second, the latest interval and the maximum interval within one second. A normal preview shows the frame of submission for the renderer. The macOS primary window can be used `FrameProfileOptions` to select `PresentationProfile::Presented`, and the physical frame that metal returns will be accompanied by a stand-alone frame.

The real-time additional application `XRACK_PROFILE_UI=1` started will also provide visual statistics for the current window, with the additional panel showing the same field. MCP `get_update_profile` also contains `viewportStatistics`. CPU records over time over the command recording slot. GPU totals and overwhelms the sampled 3D rendering and calculation channel. The final 2D synthesis and presentation is at other stages, and the Live Attach presentation feedback is shown separately. A maximum of 64 video-port records per frame and 512 channel timetamps, with three retorts skipping the frame during full-time GPU sampling.

### Inspect a running application

In **Recent calls**, enable **Signals only** to isolate emissions. Select an event to see its call chain, the number of connected host listeners when it began, and each retained DSL slot in execution order with source locations and elapsed time. Slots recorded under an older source revision remain visible. Trace history is bounded, so some earlier calls may have expired. Values remain hidden unless the app was launched with `XRACK_DEBUG_VALUES=1`.

Start application in the heat load mode, running **XRack: Sync Editor to Running App** in VS Code. Component trees can see component properties, type and writeability of values, and sampling of records and models. attribute next to **Definition** jumps to the statement. **Recent calls** Keeps the recently completed XR Recon Control Processor, which can view the call chain, time-consuming, parameter type, and the corresponding call and defined position of the current source version.

When searching for examples using Bazel, you can clearly specify the session discovery directory.

```sh
XRACK_LIVE_PROJECT="$PWD" XRACK_DEBUG_VALUES=1 bazel run //examples/async_demo:async_demo_live
```

Generated Rust Live components expose `try_new()`, `try_get_*` and `try_invoke_*` for reporting startup, property evaluation and callback errors. Use `ui.global_Session()` for an exported `Session` global, just as in AOT. Its handle follows accepted edits and shares the window's state with all pages. Live checks the opened component and the exported globals against the Rust API compiled into the application. Adding a UI property or editing an unrelated window can reload in place. Rebuild to use new Rust accessors or change the compiled contract. See [which edits can reload in place](mobile.md#which-edits-can-reload-in-place).

Starts with `XRACK_DEBUG_VALUES=1` the application to capture additional values of the adjuster, the return value and the existing cache of private properties. Private bindings that have not been requested or that have lapsed are shown to be no caches. Call history has a capacity cap. The frame before the heat load is still visible and the source jump is open only to the current version. This panel shows the XR call frame in the interpreter. The stacks and breakpoints within Rust and Python hosts are provided by their respective debuggers.

On MacOS or Linux, you can send the same development session to the MCP client. Configure `stdio` start-up commands and parameters such as:

```json
{
  "command": "node",
  "args": [
    "/path/to/xrack/crates/xrack-lsp/vscode/xrack-mcp.js",
    "--project",
    "/path/to/workspace"
  ]
}
```

Select the application first `list_sessions` and then use `get_ui_tree` or `get_node` values. Reads a public string or log model using `read_model` page breaks, checking whether `modelRevision` is consistent when continuing to turn over the page. Checks the latest calls with `get_calls` and `get_call_stack` and the source version of the heat load error and application with `get_diagnostics`. These query tools only read the development sessions that are running in the workspace. When the open value is captured, use data suitable for sharing to debug the client.

`get_update_profile` `renderSamples` contains layout preparation subrogation `preparedRevision` and current frame `sceneChanges`. For example, `pooledRows` and `reusedRows` can be used to observe changes in identity when virtual lines leave and re-enter the view. `measure` The number of actual layouts `layoutRuns` for statistical measurement of input changes.

### Record interactions and analyze updates

Starts the recording and sampling when thermal load example is activated. Text recording additional requirements `XRACK_DEBUG_VALUES=1` will skip password input.

```sh
XRACK_LIVE_PROJECT="$PWD" XRACK_RECORD_UI=1 XRACK_PROFILE_UI=1 XRACK_DEBUG_VALUES=1 \
  bazel run //examples/async_demo:async_demo_live
```

Export JSON to **Sync Editor to Running App** panel point **Copy Recording**, or to MCP `get_recording`. The first record of the only ID button clicks in the main window, the text box submission text, and thermal reloading of the successful application. Repeating lines, touching gestures and unnamed targets need to be independently validated. Recording the upper limit will mark the cut. Additional settings for development applications `XRACK_CONTROL_UI=1` MCP can be called `click` and `fill` by the current source code. Actions are interactively processed through the hit test and input of the window. An assertion can also be written back with the `wait_for_property` waiting attribute value or model line number.

```sh
bazel test //tests:ui_replay_test
XRACK_REPLAY_FILE=/absolute/path/recording.json \
  bazel run //tests:ui_replay_test -- replay_recorded_actions
```

To convert clicks and fills in the same source version into independently run tests at the Attach panel point **Save UI Test**. When you select a saving position, you can add an open attribute or focus to the generated `.xrtest`. Opens the test file and runs **XRack: Run UI Test**, the output panel will show the number of steps passed and the first failed site. Recording with thermal load steps is still available **Copy Recording** for export for exclusive playback. See [Declared UI Test](testing/README.md#declarative-ui-tests).

### Follow an input to a submitted frame

Run a live interpreter session with UI profiling enabled. In **Attach to
Running App**, open the update plan and trigger a named button. **Observed
work** groups the click, writes, dependency invalidations, binding scopes,
reads, cache hits, text measurement and directly attributed GPU uploads by
source generation and submitted frame. Selecting an element highlights its
events. The same records are available through MCP `get_update_profile`
with an optional numeric `frame` filter.

* A write includes the old value only if it was already available and
  current. Numeric and boolean values are shown. Strings and complex values
  are omitted. Inspecting a write never forces a lazy property.
* A binding scope measures the expression and any nested work. A read
  identifies a consumer in the reported scope. An invalidation identifies
  the originating property when known. The compiler's render inputs remain
  potential dependencies, including branches that did not execute.
* Layout decisions and shared batches belong to the frame. An element
  receives a byte count only for tracked uploads in its own scope. A missing
  count does not prove that no GPU work occurred. A sample with no frame is
  still pending or was never submitted. Presentation is a separate event.
* Each sample retains up to 256 events and reports truncation. UI test
  timelines retain the latest 32 steps. Test step numbers are independent of
  native frame numbers.

Use the frame buttons in **UI updates** to pin a submitted frame. **Latest**
resumes following the stream. A dot marks a recorded click. Compare the
selected frame with its predecessor, including render worker queue time,
scene reuse and deferred redraws. The history resets across source
generations. Expand **Observed events** to see the ordered sample. A link
from a write to a later read means that the binding read that property in
the frame. It does not establish that the write was its only input. Source
links require a unique match in the current compiler plan. For offline
captures see [frame comparison](testing/profiling.md).

### Reproduce a failing UI test

Run **XRack: Run UI Test** on a saved test in a trusted workspace. When an
assertion fails, the extension saves `replay.xrtest` and `failure.json` in
a private temporary directory. The report includes the event prefix, the
actual assertion value, a bounded snapshot of scalar target properties and
available source locations. **Go to source** opens the mapped declaration
or click handler. Replay uses the current source files and assets. The
recording contains literal test input, so review it before sharing.

The bundled preview host replays the prefix with the interpreter. The
comparison shows the state before the last input, the final state and
changed pixels within the final viewport. These are fresh GPU snapshots,
not a golden-image assertion. Use **XRack: Replay Last UI Test Failure**
after an edit, or open the saved test and run it directly. Without a GPU
the event prefix and JSON report still work.

```sh
bazel build //crates/xrack-preview:xrack-preview
bazel-bin/crates/xrack-preview/xrack-preview --replay-ui-test replay.xrtest .tools/ui-replay
```

| Capability | Interpreter | Rust AOT |
| --- | --- | --- |
| Named element and click handler source locations | MLIR locations | Generated source metadata |
| Scalar write and binding events during an instrumented UI test | Yes | Yes |
| Failure report and replay prefix | CLI JSON and VS Code | Generated Rust test failure artifacts |
| Interactive `.xr` breakpoints, stepping and live inspection | Yes | Use a native debugger for compiled Rust |
| VS Code image replay | Interpreter | Re-runs the input through the interpreter |

For generated tests and native debug builds, set a Rust function breakpoint
on `xrack_runtime::action_trace::enter_statement` and inspect its `location`
argument. A panic hook can call `xrack_runtime::action_trace::current_statement()`
before unwinding to read the innermost instrumented handler location. Only
statements retained by MLIR with source locations have probes. Release
components omit them.

### Replay an asynchronous search

[Return to scene](../tests/tooling/async_search_scene.json) search sequence `cloud` and `sensor` and change the result line from 30px to 42px. The scene delivers the result of request 2 and then the late request 1. Both backends cross-reference the query, load the status and results at each step. In the interpreter, source version 1 saves 42px layouts after reloading. Rust AOT performs the same input and business assertion, using the layout that it generates when it is constructed.

```sh
mkdir -p .tools
XRACK_REPLAY_FILE="$PWD/tests/tooling/async_search_scene.json" \
XRACK_REPLAY_REPORT="$PWD/.tools/async-search-replay.html" \
  bazel run //tests:ui_replay_test -- replay_recorded_actions --exact
```

Opens the generated HTML with a browser. Drag the slider or press the left and right arrow keys to see the labels and row heights of the two backends of the same step, the actual materialization results. The list in the report is based on the nodes that walk through the layout process and is suitable for checking text and status.

Expand **Changes and update counters** to link the current operation to the previous and subsequent `query`, `loading`, `result-query` and `results`. The report records the actual attribute value of the step, the Cache Cache, the number of window-free layouts, line exemplification and naming visual binding readings. The step in which the old request was rejected could directly check that the properties were empty and not re-programmed.

**Structured events** Shows the events `tracing` received at the same step. You can write down the source code id, the processing results, the properties used by the host for sending and processing the query along `request_id` and the corresponding updates. Writes the event record attribute and Rust call position, with actual back-to-back values read from the step snapshot.

It can be. **Copy Recording** Exported JSON started making new scenes. Set `version` to `2` and assign each `complete_search` a request number starting with 1 and fill in `rows` in the order in which you want to repeat it. `expect_searches` The order of the confirmation request plus `expect_property` and `expect_results` assertions. Specifies `reload_layout` the only replacement position in the current source code for each of the `before` and `after` lists for writing `edits`. Saves JSON to re-execut and can also be submitted as a test kit. The original version 1 recorded files can still be played back directly.

### Inspect live search requests

```sh
XRACK_LIVE_PROJECT="$PWD" XRACK_PROFILE_UI=1 bazel run //examples/async_demo:async_demo_live -- --trace
```

Appends a running application, select the request number in **Request traces**, check the background completion, UI processing results and properties written. The terminal will output the same `xrack::diagnostics` event stream., a UI update lists the number of requests associated with the batch. This model will also open the window to update sampling. Event fields include the requested number, the source id, the attribute name and the source location of the processing result and the writing.

### Inspect layout frame by frame

Dynamic time axis uses [AnimationsDemo](../examples/layout/layout.xr) linear strips and delay slow bars. XRack transitions by 10 milliseconds to check the alignment of layout coordinates at both back ends, and then export the image of the interpreter with GPU. Drag the slider to see the original rendering and the layout boundary of the two elements at the time.

```sh
mkdir -p .tools
XRACK_MOTION_REPORT="$PWD/.tools/motion-timeline.html" \
  bazel run //tests:ui_motion_timeline_test -- sample_animation_timeline --exact
```

Each sample frame table also shows the time-consuming values of plugins, layouts, drawings and GPU reading back, and PNG coding. Draws and reads back a wall clock time count that is operated by the whole section, including CPU submission and waiting. Modifying examples `animate` of time, delay or `cubic-bezier` The report can then be regenerated for comparison. Call General `bazel test //tests:ui_motion_timeline_test` will verify the sampling coordinates.

In the VS Code preview, inspect the scene tree to see the component, slot and root inputs for each scheduled branch. A staged edit becomes visible in the inspector only when the preview activates that revision. Slot numbers are local to a compiled component and can change after a reload.

With `XRACK_PROFILE_UI=1`, the attached app's **UI updates** section lists compiler decisions and measured window updates. Choose **Render input** to find branches reading a particular property. The source link uses the original compiler entry, including when the list is filtered. For anonymous branches, select the root to browse the complete plan.

MCP clients can pass `component`, `element` and `inputProperty` to `get_update_profile`. The filters combine by exact match. For example, pass `component = "AsyncDemo"` and `inputProperty = "loading"` to locate the status row in the async search example. The plan lists potential reads. Timing, property evaluations, cache hits and materialized row counts still cover the whole window. CPU timings exclude GPU execution.

You can also export the plan directly from the compiler and take it back to the source position to check the repainting tags, static sub-trees and line cache decisions by control.

```sh
bazel run //:xrackc -- --emit update-plan examples/async_demo/async.xr
```

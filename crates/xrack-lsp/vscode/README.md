# XRack for VS Code

## In this release

Use **XRack: Open Live Preview** on the [card animation](https://github.com/smallsunsun1/xrack/blob/main/examples/layout/deal.xr) or the [selection demo](https://github.com/smallsunsun1/xrack/blob/main/examples/layout/gestures.xr). Try `AnimationStep::Stagger` for a row of items. Type `motion.item-progress(` on an `AnimationSequence` instance for parameter help. Follow an imported alias with **Go to Definition** to inspect the standard module.

For a horizontal strip, import `RangeGestureHandler` from `xrack/ui/range_gesture.xr`. Type `activation-` for the upward activation threshold. On a nested `SwipeGestureHandler`, `swipe-priority` breaks ties and `gesture-revision` discards a stale interaction after a model change.

## Editing and navigation

Run **XRack: Show MLIR Optimization Report** from an open `.xr` editor.
Pick a pass to inspect its changes, then choose a location to jump to the
source. **Retained expressions** shows examples of loops with calls or
observable writes and queries that still require list ordering. The report
includes unsaved imports. If you edit the source while inspecting the report,
run the command again to refresh the locations. Use the bundled compiler or
configure `xrack.preview.compilerPath` to a build with `--emit optimization-report`.

The extension adds definition navigation, semantic highlighting, context-sensitive completions, diagnostics, a component outline, and live previews for `.xr` files. The Rust server reuses the XRack parser and semantic analyzer.

Use **Go to Definition** (F12 or Ctrl/Cmd-click) on properties, component IDs, callbacks, signals, parameters, repeat bindings, record fields, and imported types. Hover for symbol information, or place the cursor on a symbol to highlight its occurrences in the current file. Semantic highlighting distinguishes declared components, records, built-in types, enum variants, properties, callbacks, and local bindings. The TextMate grammar provides highlighting while the server starts.

Use **Find All References** or **Rename Symbol** (F2) to work across the open workspace's `.xr` sources and their imports. Renaming an explicit import alias updates the alias and its local uses. Renaming an exported component updates the original name in import clauses and leaves explicit aliases intact. Rename checks the affected scopes and rejects edits that introduce a declaration conflict or change which declaration a reference resolves to.

The server reports progress while indexing workspace files in the background. Unsaved edits take precedence over disk contents. Rapid changes are grouped before diagnostics and indexing run. File watcher events update the affected entries, and closing a document restores its saved contents. Reference and rename requests wait for pending index updates and can be cancelled while waiting.

The workspace index is cached in VS Code's extension storage. On restart XRack checks saved file contents and import paths before reusing references. Changed files and affected importers are rebuilt. Unsaved buffers stay in memory.

Definition and rename use the compiler's resolved declarations where available, including inherited members. The editor index continues to provide navigation while a file is incomplete. Use **Go to Symbol in Workspace** to find components and records. In an element or type position, completion can offer an exported declaration from another file and insert its import when you accept it.

Callback calls show parameter names and types as you type, including the active argument in nested calls. Ctrl/Cmd-click an import path to open its file. When a diagnostic reports a missing component, use **Quick Fix** to import an exported component with that name.

Use **Format Document** to format a `.xr` file. The formatter uses the editor's tab size and space settings and preserves comments and string literals. The XRack repository enables formatting on save. To enable it in another workspace, add these settings to its `.vscode/settings.json`.

```json
{
  "[xrack]": {
    "editor.defaultFormatter": "SunJiahe.xrack",
    "editor.formatOnSave": true
  }
}
```

Inside a component, type a property prefix such as `back` in a `Rectangle` or `wi` in a `Window`. Accept a suggestion to insert the binding and place the cursor at its value. When editing an existing binding, completion replaces the property name and preserves the value. Type `{` to see writable properties and event handlers, or select `clicked` to insert a handler body. In expressions and handlers, use `root.`, `self.`, or a named element such as `field.` to see the receiver's properties and methods. Press **Ctrl+Space** to reopen suggestions.

Property suggestions use the control's built-in type and its inherited interface. Component instances offer their public inputs and supported layout properties. Read-only state such as `has-focus`, `layout-width`, and `frame-count` appears in expression completion for the corresponding controls. The generated control reference uses the same property names, types, and binding access.

If `import { Card as Tile } from "widgets.xr";` introduces a component, `card := Tile { }` makes its public properties and callbacks available after `card.`. In the instance body, selecting a callback inserts a handler using its declared parameter names and shows the return type. Open files are read from the editor buffer, so unsaved changes to exported members show up in completions.

With the `from "widgets.xr"` path in place, completion inside the import braces suggests exported components and records. A preceding font import can stay in the same file. In `for item[index] in root.people : Text { ... }`, a declared `[Person]` model lets `item.` suggest the record's fields and shows `index` as an `int`.

Install the VSIX for your platform with **Extensions → Install from VSIX…** and open an `.xr` file. The platform package includes `xrack-lsp`, `xrackc`, the `xrack-preview` host, and runtime sources for the generated-code fallback.

Type `Math.`, `Strings.`, `Model.`, or `Log.` for built-in functions and constants. Type `@` for constructs such as `@tr`. Hover over a built-in to see its signature and usage. Signature help follows the active argument in calls such as `Log.write(LogLevel.debug, Strings.format("count={}", root.count))`, and `LogLevel.` offers all five levels inside `Log.write`.

## Create a project

Run **XRack: Create Project…** to choose a desktop, mobile, game or Studio
template, then select the parent folder and enter a new folder name. The extension
opens the entry file. It starts Live Preview for `.xr` files. To edit a Studio scene,
open the generated folder in Studio. This command works with the packaged extension
without a checkout or a separate CLI installation.

## Live preview

The platform VSIX includes the media backend for `MediaPlayer` and `SoundEffect`. Use **XRack: Open Live Preview** to play or seek a video. In `examples/sound_effect/sound_effect.xr`, click the play button or press F2 with the preview focused to trigger a preloaded WAV. In a source checkout, build the media-enabled host with `bazel build --config=media //crates/xrack-preview`. Relative media paths are resolved from the `.xr` file. FFmpeg source and build inputs are available with each XRack release. [XRack releases](https://github.com/smallsunsun1/xrack/releases)

Open a saved `.xr` file and choose **XRack: Open Live Preview** from the Command Palette or use the preview button in the editor title bar. The side panel follows edits to that file and its open imports, including unsaved edits. Use the component dropdown to choose an entry component. Click buttons in the preview to run their XRack handlers and see the updated component state. While a new frame is building, the previous frame stays visible. Compiler errors appear above it and clear automatically after the next successful render.

For supported components, the bundled preview host loads optimized XR MLIR into the XRack interpreter and keeps the XRack wgpu renderer alive across edits. Click a text input to type or paste into it, and click a slider track to change its value. Use the wheel to scroll a viewport or click its scrollbar track. Supported transitions and animated GIFs play in the panel. PNG, SVG, sprite atlases, and nine-slice images use the same renderer as compiled components. Source edits create a fresh component instance, and a failed edit leaves the previous frame available. This path requires a working graphics adapter. Components that use operations the interpreter does not yet support use the generated-code preview, which requires Cargo and a compatible Rust toolchain. In a source checkout, build the preview host with `bazel build //crates/xrack-preview`. Use `xrack.preview.compilerPath` to configure the compiler for the generated-code preview.

Drag the canvas background to move the preview. Turn on **Pan** or hold **Alt** to drag directly on the component. Use **−**, **+**, or **Alt + wheel** to zoom, the percentage button to return to actual size, and **Fit** to keep the component centered and within the panel. Trackpad pinch also zooms the view in Pan mode. These controls change the view of the rendered component while preserving its layout and state.

Open **View → Output** and select **XRack Preview** to see UI logs as handlers run. For example, `Log.debug(Strings.format("count={}", root.count));` prints the current value together with the component and source location.

Window presentation commands update the preview component's window state inside the panel. If the component calls `minimize()`, use **Restore preview window** to show it again.

Use **Pause clocks** in Live Preview to freeze game, frame and timer callbacks while you interact with the scene. **Step** advances to the next active game tick and highlights changes in cached public properties. You can watch enum variants, positions, rotations and 2D or 3D transforms. When no fixed clock is running, each step advances by about 1/60 second. **Resume clocks** continues from the displayed time. In `examples/relay-outpost/chain-drill.xr`, pause the clocks, click **Light** and **Heavy**, then select `hits` and choose **Next change** to stop at the first hit. Choose it again to reach the second. Each search runs up to 120 steps. **Stop** ends it after the current step.

To rewind a game with `export-save` and `import-save`, choose **Pause clocks** and **Record history**. In **Switchline**, use **Next change** on `reserved`, then `arrived`. Drag the slider back to the siding, try **Reverse** and continue stepping. **Back** and **Forward** restore game saves. A different input replaces later states when it changes the save. **Keep game** preserves history across compatible edits.

History is local to the paused preview. It retains up to 256 states within an 8 MiB budget. **Clear history** and **Resume clocks** discard the recording. Use **Save Game…** to keep a state across sessions. Include all gameplay state in your save hooks. Transient pointer and focus effects are reset on restore.

In the interpreter preview, open **Inspect** to see the rendered element tree and the component's public property declarations. Select an element to highlight its visible bounds. The tree shows which element has focus and which elements are disabled.

In a 3D preview, turn on **3D Edit** and select a model in the image or a node in the **3D scene tree**. The tree groups nodes by viewport and shows cameras, lights, probes, and spatial panels. Selecting a declared node shows its properties and can navigate to its source, including an imported component. **Go to source** reveals the matching declaration. In the current file, edit explicit transform literals and choose **Apply to source** to update the unsaved editor buffer and redraw the preview. Expressions and inherited values stay read-only. A selection outline shows its clipped viewport bounds, including individual instances and mounted 2D panels. Use **Frame selected** to bring the selection into view, then **Reset camera** to return to the authored camera. Framing is scoped to the preview window. After framing, turn on **Navigate** to orbit by dragging, pan with Shift-drag and move the camera with the wheel. Alt + wheel zooms the preview image.

Drag a visible X, Y, or Z handle to move the selected model in its parent's coordinate space. The handle and value follow the drag, and releasing applies a single undoable edit and redraws the scene. The preview pauses automatic frame updates while 3D Edit is enabled.

For static mesh references, **Reveal asset** locates the file in Explorer. **Replace mesh…** opens a file picker and updates the selected record. Import options are retained. Inherited mesh references are overridden on the selected record.

### Directional animation

Open `examples/relay-outpost/vector-stride.xr` to try a shared 2D sprite and 3D animation cycle. The editor completes clip names in inline `AnimationBlendPoint2D` records by following the corresponding `AnimationBlendPose3D.sample` binding to the glTF source. **Keep game** preserves the direction, contact count and animation phase while editing.

In **Switchline**, compare the first slot on a level crossing with the bridge raised. Try **Reverse** during motion or close the siding from the map. The `CooperativeNavigation3D` controller keeps the trains on their current links until the slot finishes. Use completion and signature help for `Navigation3D.plan-traffic` and `traffic.position`.

**Switchline** and **Passing Bay** support **Keep game** across compatible edits, plus **Save Game…** and **Open Game Save…**. In Switchline, pause the preview clocks and watch `reserved` while the trains run. Click **Reverse** during the crossing, then edit the title. The next step continues from the same position with the new destination queued. In Passing Bay, try **Send back** mid-move to test the same behavior on a tile map.

Try `examples/relay-outpost/lane-shift.xr` for two-way traffic on a live navigation grid. Launch both couriers, close both lanes and reopen one. The preview shows `waiting`, `replans` and `diversions`. Turn on **Keep game** to restore poses and gate states after an edit. Type `grid.ground-` for route completion or jump to the implementation of `DynamicNavigationGrid3D`.

Use `examples/relay-outpost/stride-run.xr` to try directional root motion with collisions. Type a quote in the `clip` field of a blend point to see the clips of the mesh connected through `AnimationBlendSpaceMotion3D.step`. Click beacon 3 in either view to see the same path around the crates on the deck and map. With **Pause clocks** enabled, select `waypoints` and press **Next change** to step to a turn. Enable **Keep game** to preserve the turns and gait across edits. Use Go to Definition on `grid.plan` to open the bundled navigation component. The included `stride-run.xrtest` plays the route with touch and mouse input and checks keyboard and gamepad controls.

### Game state machines

With `GameStateMachine` imported from `xrack/ui/state_machine.xr`, type a quote in `start`, `active`, `ticks-in`, `send` or the event argument of `send-if` to complete the state or event names declared inline on that machine. Use **Go to Definition** to find the matching declarations. Open `examples/relay-outpost/orbit-lock.xr` and watch `phase` with **Next change** to see the 3D dial and 2D timer follow the same transitions.

Turn on **Keep game** to transfer a game's save data across unsaved edits in Live Preview. This opt-in control requires both `export-save` and `import-save`. The editor imports the save into a fresh instance before switching to it. Only the data in the game's save transfers. A rejected save keeps the old game running. Turn off **Keep game** to retry without transferring the save. In Orbit Lock, **Save point** and **Restore** are in-game controls. Use **Save Game…** and **Open Game Save…** for files.

### Game replay files

Open `examples/beacon-relay/drift-replay.xr` in Live Preview. Choose **Open Replay…** to load a `.replay.json` file recorded by the native game, then use **Step** or **Play** in the game. **Save Replay…** writes a replay that the native game can open.

The interpreter preview shows these controls when the root component exposes `import-replay(tokens: [string]) -> bool` or `export-replay() -> [string]`. The file is a JSON string array up to 1 MiB. The component checks the game-specific replay data before applying it.

Open `examples/beacon-relay/outpost-traverse.xr` to try **Save Game…** and **Open Game Save…**. These controls use the component's `export-save() -> [string]` and `import-save(tokens: [string]) -> bool` callbacks. The example restores the player position and hatch state after the destination sector loads.

### Inspect a 2D and 3D game world

Choose **Pocket Port** in **XRack: Create 2D/3D Game Project…**. In `pocket-port.xr`, run **XRack: Open World Inspector**. Click **Charge → Carry → Cross to Ridge → Park** in the embedded scene. Select `power-box / cell` and cross back to watch its lifetime, room, ticket, 2D center and 3D position change. **Store** and **Recall** let you compare a checkpoint with the running scene.

**Go to placement** opens the instance in the window. **Open prefab** visits the part in `port-kit.xr`. Use **New beacon** in the harbor to inspect a runtime instance with only a prefab definition. Select `reserve / bulb`, then click **Retire → Rebuild**. The selection follows the logical part across the change of ticket. The panel runs a private interpreter preview. Editing the window or an imported file restarts that preview. The play view leaves your files unchanged.

Check **Colliders** in Pocket Port and click **Crew →** three times. The cyan body and dashed amber sensor turn green when they overlap. Click a contact to inspect its other part. In **Edit layout**, drag the colored squares to change the 2D or 3D box. Release to write one unsaved edit or press Escape to cancel. Choose a capsule, sphere or box alongside **Add shape**. Select the courier's second shape to resize its head. Use **Apply** to edit local offsets and sizes. All shapes on the part share a role and collision filters. Older inline box lists can be converted with **Upgrade box declarations** in the inspector. Complete `WorldCollider.id` from placements and `part` from the matching prefab, including imported aliases.

Click **Colliders → Dynamics** and select `scout / body`. Use **Jump** in Play to watch the map and 3D view track the same rigid body. In **Edit layout**, click **Impulse**, **Step** or **Run**. Pause to inspect velocity and **Reset** to discard the test. Change the mass from 1 to 2 kg and click **Apply**. The same impulse now gives the courier half the initial speed. Use **Spatial** to unlock Z motion. The panel edits literal `WorldRigidBody` records in one undoable operation.

In Pocket Port, choose **Edit layout → Colliders → Dynamics**, select `scout / body` and enable **Pause on impact**. Set the threshold to 1 N·s, then click **Impulse → Run**. The inspector pauses on the first qualifying physics step. Select a contact point to highlight its normal in both views. Click `dock / deck` to inspect the same impulse from the opposite side.

Click **Edit layout** to open a room at its initial placements. Select a white marker or a tree row, then drag a colored axis in either view. The live image follows the drag. Release to update the unsaved `.xr` document once or press Escape to cancel. Hold Alt to bypass **Snap**. The numeric controls edit off-screen placements too. **Place copy** creates an instance with a new ID. **Remove** takes two clicks. **Undo** and **Redo** preserve the exact original source. Switching back to **Play** starts a fresh game.

Use a local literal placement list and a named map and scene that each draw `for part in world.entities`. The editor links both views for literal `GameWorldSpace.pose` arguments. Explicit `GameSpawnPose` records have independent 2D and 3D fields. Computed poses remain read-only.

Use **Rotate** to drag a degree ring or **Scale** to resize the selected prefab along its local axes. On the map, rotate around Z and scale X or Y. In 3D, all three axes are available when visible. Select **Reset** to reset the current tool. The editor adds a `WorldTransform` declaration on first use. Its ID links to the original placement. Copy and removal update both declarations within a single undo step. Numeric scale factors range from 0.01 to 100.

Shift-click markers or tree rows to select multiple placements, or drag a box across the scene. The first selection remains active. Use **Individual** to change each placement around its own center, or **Active** to orbit the selection and scale it uniformly about the first root. **Copy group** accepts an ID prefix and selects the copies. **Remove group** takes two clicks. Each action updates the unsaved document in one undo step. Press Escape to discard a drag or choose **Keep active** to clear the other selections.

Check **Edit shared prefab** in **Edit layout** to change part hierarchies. Drag `power-box / cell` onto `arm` in Pocket Port, or use the **New parent** menu. **Keep world pose** rewrites the literal local pose to keep the cell in place. **Keep local offset** preserves the local expression. The edit targets the defining file, including an imported `port-kit.xr`, and affects all its instances. Panel undo and redo follow the edit order across files. The language server filters out the part itself and its descendants.

For a runtime-only change, click **Link cell → Extend → Unlink cell → Retract** in Play. The cell follows the arm until it is unlinked. The dock adds a fixed body and changes the sample layout to `pocket-port/3`. Use a new game with this template.

### Arrange reusable motion clips

Choose **Prism Stage** in **XRack: Create 2D/3D Game Project…**. Open **XRack: Open Clip Sequencer** on the new file. Drag segment edges to trim and drag an incoming segment to change its crossfade. **Reverse** swaps its source times. Choose a library chip to append a clip or use **Earlier** and **Later** to change the order. Changes update the unsaved source. Use Escape to cancel a drag.

**Open clip** visits the shared resource in `dance-library.xr`. The LSP completes clip and channel names across imports and uses open buffers. Use named `ClipSequence` instances with an inline segment list and a literal library or direct library binding. The panel seeks without firing game cues. **Live Preview** runs the actual game with J and K as the two actions.

### Edit property curves and layers

Choose **Sky Rings** in **XRack: Create 2D/3D Game Project…** and run **XRack: Open Curve Editor**. Click a track label and drag a point or a cubic tangent handle. Insert keys between points without changing the motion, edit event flags, and adjust mixer weights while watching the scene. Escape cancels a drag. Release updates the unsaved document. **Go to source** selects the row. Editing source outside the panel clears its undo history.

The editor groups named `FloatTrack` instances by their direct binding to a named `AnimationTimeline` in an exported window, for example `time <- flight.time`. It supports up to 64 tracks and mixers per group and 512 inline rows per list. Edit computed fields in source. The embedded interpreter seeks silently. Choose **Live Preview** to play with events and keyboard input.

### Edit an IK pose and its timeline

Create **Crane Loop** from **XRack: Create 2D/3D Game Project…** and run **XRack: Open IK Timeline**. Choose a 2D or 3D track and select a diamond. Drag the target or the 3D bend pole, then release to update the unsaved source. Use Escape to cancel. The XY, XZ and ZY views preserve the hidden coordinate. Drag a diamond to retime it. Enter a curve and an event in the inspector. Between keys, **+ Key** captures the interpolated pose. **Go to source** selects the corresponding record.

The panel seeks the application's IK tracks with game clocks paused. Open **Live Preview** to play with events enabled. Named two-bone solvers also support pose inspection. Use literal times and inline key lists up to 512 rows. Computed expressions remain editable in source. Undo and redo history resets after an external text edit.

### Edit and run an animation graph

Choose **Animation Relay** in **XRack: Create 2D/3D Game Project…** and run **XRack: Open Animation Graph** on the resulting file. Click **Run scene**, then **Start**, **Move**, **Strike** and **Hit** inside the embedded preview. Four **Step 0.25 s** clicks take both characters back to `moving`. The green edge shows which transition won. Select **Follow edge** and **Go to source** to find its guard.

Drag a port to a state to create a transition, select an edge to edit it, or use **+ State**. **Apply** edits the unsaved document and restarts the embedded interpreter. **Undo** and **Redo** work until the next outside edit. The editor handles inline lists of up to 512 records each. Computed guards stay in source. A state rename covers literal endpoints and direct `start` and `named` calls in this graph. Check other references manually. The scene needs a named graph in an exported window. For keyboard and gamepad input choose **Live Preview**.

### Edit a joint map

Open `pose-echo.xr` and run **XRack: Open Joint Map**. Choose a clip, drag the timeline and orbit either model. Pick a source joint and its destination on the models or in the two hierarchies. **Apply** updates translation scale and selection, **Unlink** removes a mapping and **Match names** links unused matching names. **Go to source** selects the corresponding record.

Each change updates the unsaved `.xr` buffer. The panel has **Undo** and **Redo** for mapping changes. Editing the source separately clears the panel history. Playback, camera and mix controls only affect the inspector. Use **Live Preview** for the application's own animation graph. The editor supports inline `JointMap3D` lists with static values and local glTF or GLB files of up to 512 nodes per side. Computed mappings remain editable in source.

### Transfer a performance in Pose Echo

Select **Pose Echo** in **XRack: Create 2D/3D Game Project…**. Play one of four moves on Scout and the taller Amber rig. Only Scout has animation clips. Cycle **Transfer** between 100%, 50% and 0%, or click **Challenge** to repeat increasingly long patterns with Amber.

Use completion in an inline `JointMap3D` to select source and target nodes from the correct glTF file. Mapped joints are filtered out. The editor flags missing and duplicate joints and mismatched ancestor mappings. **Keep Game** can preserve a gesture while you edit the map.

### Align the boots in Step Deck

Select **Step Deck** in **XRack: Create 2D/3D Game Project…**. Change pad heights with A and D, tilt with T and hop with Space to lock three matching positions. Toggle **Joints** to inspect the legs in both views. Switch off IK to compare the actual boot positions against the moving surfaces.

Type inside the leg selectors for suggestions from the current glTF or 2D skeleton. Selecting a hip limits knee suggestions to its children. Go to Definition on a 2D bone follows the binding into `runner-rig.xr`. The included playthrough covers restoring during an incline and mid-hop.

### Race both lanes in Twin Run

Choose **Twin Run** in **XRack: Create 2D/3D Game Project…**. Press **Auto run** and **Jump** at each orange hurdle, or steer with A/D and jump with Space. Hold Shift to sprint. Tapping either track also jumps. Reach the mint gate with both runners before time runs out.

Press **E** or **Wave** near each hurdle to light the two bonus beacons. Both rigs share the arm gesture while the legs keep moving independently. Open `runner-rig.xr` to complete a bone name inside `rig.joint("…")` and jump to its declaration. In the 3D layer, complete `clip-name` and `root-node` against `courier.gltf`.

Select **Follow** for a close view of the skinned 3D runner. The clip, transition and gait phase appear below the track. Walk into a hurdle to freeze the gait and switch to the brace pose. Choose **Full track** to see both hurdles again. The project includes `courier.gltf`. In `CharacterAnimator3D`, complete the root node and animation names against the selected asset.

Pause **Live Preview** to compare the 2D tile character and the 3D capsule. Watch `flat-height`, `depth-height` and the two footstep counters. Use **Keep Game** to preserve the input tape across a layout edit. The bundled `twin-run.xrtest` includes a mid-jump checkpoint. The shared `CharacterMotor` lives in `xrack/ui/character_motor.xr`.

### Run the Orbit Yard crane

Choose **Orbit Yard** in **XRack: Create 2D/3D Game Project…**. Press **Bend arm**, **Pick up**, **Base +90°** twice and **Deliver** for the first load. Wait for each movement to finish. You can also tap the pivot, elbow and gripper in the 3D dock or on the map. Hover over `pool.attach`, `pool.reparent` and `pool.move-local` in `orbit-yard.xr`, or follow them to `xrack/ui/spawn_pool.xr` with **Go to Definition**.

Click **Show colliders** to inspect the gripper and payload. Pause before **Deliver** and step eight ticks. The cargo is now under gravity. Inspect `height-m`, `speed-y` and `controlled`, then rewind or reload while it falls. The two sensors check the map and the 3D pad before the score changes. Completion covers `Physics3D.drive-bodies` and the pooled `sync-rig`, `kinematic-for` and `drive` members.

For an in-motion checkpoint, pick up a crate, pause the clocks and start turning the base. Step five times and choose **Save Game**. The two views share the arm hierarchy, including the suspended crate. Choose **Open Game Save** to continue the turn. Use **XRack: Run UI Test** on `orbit-yard.xrtest` to replay all three deliveries and verify saves during pickup, rotation and release.

### Match pieces across 2D and 3D

Choose **Prism Link** in **XRack: Create 2D/3D Game Project…**. Select the first turquoise block on the 3D board and its twin at the bottom right of the 2D map. The same six slots power both views through all three stages. A repeated tap deselects a single piece. Pause the game clock before selecting the second piece, then step through the 12 ticks until both slots are released.

The generated project includes `prism-pieces.xr`. **Go to Definition** on `PrismTile` or `PrismPiece` opens its implementation. The first draws a touch target at the 2D coordinates declared by the component. The second provides a 3D subtree for `Repeater3D`. Both repeat over `pool.instances`. Each piece keeps its own tap counter while other pieces disappear. Reusing a slot creates a fresh component for the new ticket.

Selecting a prism mounts a type-specific badge and a 3D highlight from `prism-pieces.xr`. Both `Loader` and `Loader3D` complete `loaded` and `unloaded`. **Go to Definition** on `pool.kind-of` opens the SDK implementation that checks the selected ticket. Changing a piece’s pose keeps the current components alive.

Open `prism-link.xrtest` and choose **XRack: Run UI Test** to replay all three stages. The `in-flight` checkpoint saves a pair five ticks into its animation. Completion and signature help cover `GameSpawnPool.spawn-batch`, `queue-release`, `cancel-release`, `flush-releases` and the typed lifecycle handlers.

### Testing alternate routes

Open `switchline.xrtest` or `passing-bay.xrtest` from a generated game and choose **XRack: Run UI Test**. In Switchline, `advance_ticks` stops at tick 53. The test takes a `checkpoint` called `siding`, runs to arrival, restores the siding and checks the same arrival with `expect_checkpoint`. It then restores the siding again and queues a reversal.

Type inside the `name` string of `restore_checkpoint` or `expect_checkpoint` for earlier saves. **Go to Definition** opens the corresponding step. The Problems panel reports duplicate names and references without an earlier save. Use `import { UiTestCase } from "xrack/ui/test_case.xr";` in a separate `.xr` test to write the same steps with callback completion and signature help.

### Stage files

Use **XRack: Create 2D/3D Game Project…** and select **Pose Echo**, **Step Deck**, **Twin Run**, **Orbit Yard**, **Prism Link**, **Lane Shift**, **Switchline** or **Passing Bay** for a portable preview and playthrough. Select **Switchyard** to create a Cargo project. The template includes two editable `.xrstage` levels, a Cargo entry point and a `.xrtest` playthrough. Open the test file for schema-based completion, then choose **XRack: Run UI Test**. `advance_frames` drives the game's `GameClock` by a fixed frame interval.

Add `// xrack: play "./game.xr" GameLevel` to an `.xrstage` file to preview its draft through an exported game component. Follow the relative file link to edit the game. The component receives the draft as `stage-text` and implements `load-stage() -> bool` and `reload-stage(contents: string) -> bool`. Return `false` to keep the current run, with an optional `stage-error` string for feedback.

Open `examples/beacon-relay/marker-workshop.xr` in Live Preview. Use **Open Stage…** to load an `.xrstage` file, edit the map, and choose **Save Stage…**. The native Marker Workshop can open the same file. If the selected file has unsaved editor changes, opening uses the draft and saving requires you to resolve the changes first.

The root component exposes `import-stage(contents: string) -> bool` and `export-stage() -> string`. VS Code chooses the path and handles UTF-8 text up to 1 MiB, while the component validates and applies the level.

Use **XRack: Import Tiled Stage…** to turn a finite orthogonal `.tmx` or `.tmj` map into a playable `.xr` entry, `.xrstage` asset, and PNG atlas. The command opens the generated entry in Live Preview. A `Collision` tile layer supplies walls, and point objects supply stage markers. Artwork layers can mix equal-size tiles from multiple PNG atlases, including external `.tsx` and `.tsj` tilesets. The importer packs the referenced tiles into one atlas and keeps their orientations and layer order. [Tiled TMX map format](https://doc.mapeditor.org/en/stable/reference/tmx-map-format/) · [Tiled JSON map format](https://doc.mapeditor.org/en/stable/reference/json-map-format/)

## Source debugging

Set a breakpoint on a statement in a `.xr` callback or function, then run **XRack: Debug Preview**. Interact with the preview to reach the breakpoint. Use **Step Over**, **Step Into**, and **Step Out** in the VS Code debug toolbar. The **Call Stack** links to XR source, and **Variables** shows locals and cached properties for the innermost call. Restart the debug session after editing the source.

## Development

From the XRack repository root, build the server and install the extension dependencies.

```sh
bazel build //crates/xrack-lsp:xrack-lsp //:xrackc
bazel run --config=vsix @xrack_pnpm//:pnpm -- --dir "$PWD/crates/xrack-lsp/vscode" install --frozen-lockfile
code crates/xrack-lsp/vscode
```

Press **F5** in that VS Code window to open an Extension Development Host at the XRack repository root. Open `examples/counter/counter.xr`. Change `count * 2` in `doubled` to `missing * 2` to see a diagnostic without saving. Undo the change to clear it. The Outline view shows `Counter`.

The extension first uses its bundled server if available. In development, it looks for the Bazel build under the workspace's `bazel-bin/crates/xrack-lsp/` directory and then for `xrack-lsp` on `PATH`. Set `xrack.server.path` to override the executable, then reload the window. The server uses stdio and can also be launched by other LSP clients.

Semantic diagnostics follow direct and transitive imports. Open buffers take precedence over disk, and changing or closing a dependency refreshes diagnostics for the files that import it. VS Code also reports changes to `.xr` files on disk. When an error is in an imported file, the dependent file shows a diagnostic with a link to the original location. Run `xrackc --check` for MLIR and resource checks.

```sh
bazel test //crates/xrack-lsp:xrack_lsp_test
```

## Packaging and Marketplace releases

GitHub Actions builds and smoke-tests all five VSIX files on pushes to `main`. You can also enable `package-vsix` on a manual CI run. The packages target `darwin-arm64`, `linux-x64`, `linux-arm64`, `win32-x64`, and `win32-arm64`. Each includes the host's compiler, language server, preview executable, and fallback runtime sources.

Build the native VSIX from the repository root. Bazel uses `aspect_rules_js` to fetch the extension and `vsce` packages from their checked-in pnpm lockfiles. Packaging and publishing use the generated `vsce_binary`. Its launcher supplies Bazel's Node.js and npm for dependency discovery. The packager arranges the locked extension packages in a portable npm layout using `package-lock.json` and includes the native binaries, fallback SDK and notices.

```sh
bazel build --config=vsix //crates/xrack-lsp:vsix
```

The package is in `bazel-bin/tools/xrack-<version>-<platform>.vsix`. To run the JavaScript tests and the native smoke test used by CI:

```sh
bazel test --config=vsix //tools:vscode_js_test //tools:vscode_vsix_test
```

### Configure Trusted Publishing

1. Sign in to [Visual Studio Marketplace publisher management](https://marketplace.visualstudio.com/manage/publishers/) and create or select the publisher. Its ID must match `publisher` in this extension's `package.json`, currently `SunJiahe`.
2. In [the GitHub repository's Environments settings](https://github.com/smallsunsun1/xrack/settings/environments), create `vscode-marketplace`. If you restrict deployments to selected branches and tags, allow release tags such as `v0.15.0`.
3. In the Marketplace publisher, open **Trusted Publishing** and create the following policy.

   | Field | Value |
   | --- | --- |
   | Policy name | XRack VS Code release |
   | Repository owner | `smallsunsun1` |
   | Repository | `xrack` |
   | Workflow | `release-crates.yml` |
   | Environment | `vscode-marketplace` |

The publish job uses GitHub OIDC via `vsce publish --oidc`. The policy supplies its publishing authorization. [Trusted Publishing documentation](https://code.visualstudio.com/api/working-with-extensions/publishing-extension#publish-with-github-actions-and-trusted-publishing)

### Publish a version

Set the extension version in `package.json` and `package-lock.json` to match the Cargo workspace. Once CI passes on the release commit on `main`, push the matching tag.

```sh
git fetch origin
git tag -a v0.15.0 origin/main -m "XRack 0.15.0"
git push origin v0.15.0
```

**Release XRack** checks the tag and downloads the verified artifacts from the successful native matrix on that exact commit. If an upload fails after some targets have been published, rerun the failed jobs to finish the release.

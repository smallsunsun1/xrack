# XRack Game Editor

Build and play [Watchtower](acceptance/README.md) to exercise the installed project, combat and replay workflow. The [game development guide](../../docs/game-development.md#where-a-gameplay-change-belongs) maps a gameplay change to its implementation and tests.

Start the independent editor with `bazel run //:studio`. The
[Studio guide](../../crates/xrack-game-editor/README.md#run-studio)
covers the project center, local recovery, native module diagnostics
and macOS packaging. The launcher in this directory supplies native Patrol and
Arena factories and registers the Rotor example. For a complete Ironwood
game, see the [multi-level Studio workflow](../ironwood/WORKFLOW.md).

Start with [painting a 2D level](#paint-a-map-in-2d), [gameplay data](#edit-gameplay-data)
or [editing a dialogue](#edit-dialogue-and-branching-choices). The same scene runs in
the desktop player and the generated [mobile player](../../docs/game-readiness.md#studio-mobile-player).

## Language and toolbar

Select **English** or **Chinese** in the upper-right corner of XRack Studio. The same
switch is on the left of the **File** panel, including the first-launch screen.
The choice takes effect immediately without reloading the scene, changing the
selection, or discarding undo history. The desktop editor remembers it across
projects. It leaves project data, asset names and packaged players unchanged.

Hover over the undo, redo and transform icons for their localized names. Select
a linked prefab to see its override, apply, reset and unlink actions. Use **File**
for manual reload or automatic file watching.

## Mixing native systems, scripts and Studio

Run the [hybrid sample](hybrid.rs) to create a project in a new folder.
Use the same project directory for subsequent commands.

```sh
bazel run //examples/game-editor:hybrid -- --project /tmp/xrack-rotor --create
bazel run //examples/game-editor:hybrid -- --project /tmp/xrack-rotor --play
bazel run //examples/game-editor:hybrid -- --project /tmp/xrack-rotor --check 120
```

[RotorModule](samples/rotor.rs) registers a reflected component and a
fixed-step ECS system. The initial speed comes from Rust. Select **Rotor**
in the component inspector to adjust the step on one instance. Hover over
the reset action on a modified field to see the Rust or prefab default.
The [actor](samples/rotor.xr) reads the current angle through the existing
typed callback and emits a pose. The example editor explicitly registers the trusted
Rotor module. Its implementation lives outside the engine. The same project
can be checked, cooked, installed and replayed from the regular editor.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$PWD/bazel-bin/examples/game-editor/editor"
"$editor" --project /tmp/xrack-rotor --check 120
"$editor" --project /tmp/xrack-rotor --cook /tmp/rotor-bundle
"$editor" --install /tmp/rotor-bundle --export /tmp/rotor-installed
"$editor" --project /tmp/rotor-installed --check 120
```

After changing Rust defaults, rebuild the native host. Open **File → Sync Rust
objects** to review generated changes. Local overrides win by default. Check
individual conflict rows to take the Rust values, then confirm. Undo reverts
one complete synchronization. Save to persist the new baseline. A project
can only request IDs and versions that the host registers. See the
[engine library](../../crates/xrack-game-editor/README.md) for the APIs.

### Linking a file

1. Open a Studio project, select an object and open **Blueprint → Source**.
   Enter a relative path such as `scripts/Hero.xr` in the file field.
   Choose **Link .xr file**. An existing file supplies the source. A new file
   starts with the current actor code. Leave the field empty to create or
   open `scripts/Actor-<id>.xr`. Use **Save** to persist the link.
2. Edit the file in a text editor. Studio checks active-scene links twice a
   second, validates each affected instance and applies a batch as one history
   edit. Local simulation can replace existing scripts without restarting the
   clock. Invalid input leaves the last working simulation intact. Repair
   missing or invalid sources before reopening or checking a project.
3. Edit nodes, or change the source in Studio and choose **Check and apply**.
   Use **Write** to publish the applied version to the linked file, then save
   the scene. A local text buffer must be applied or reverted first. If both
   copies changed, export a separate copy before choosing **Reload** to take
   the disk version. A reload is undoable. Undo never rewrites an external
   file. **Unlink** keeps the current source on this instance.
4. In connected workspaces, **Run** and **Update trial** stage the current
   script snapshots. A trial may run unwritten graph edits. **Write** changes
   the source on the original filesystem even if the trial is discarded.
   **Save copy** includes the scripts in its own Studio folder. File links
   require a project workspace (`workspace: 1` for a game manifest).
   An isolated map or a temporary checkout without a workspace still supports
   ordinary one-time import and export.

A linked actor stores its project-relative file name in the existing shared
component key and a full source snapshot in the scene. The reserved path is
`scripts/<name>.xr` where the stem has 1–64 ASCII letters, digits, hyphens
or underscores. Symlinks and parent traversal are rejected. The blueprint
subset and 32 KiB size limit still apply. Existing named shared components
remain scene-local. Detach a project template or a named group before
linking a different source. Snapshots travel over the existing protocol,
so neither the remote host nor the runtime needs access to a script folder.

Studio generates a sibling `*.xr.fields.json` for linked files on explicit
link, write, save or project indexing. The XRack LSP uses this optional
index for completion and hover in scalar `root.read-int("Rotor", "angle")`
and `root.write-int.emit(...)` calls, including the float and bool variants.
Suggestions include only fields available to every linked instance in the
project. The index contains no live values and does not grant permissions.
Rust still checks actual field access at load and execution time.

During local play, spawn a copy and pause. Select **Keep prefab and stop**
to add one new object and its prefab to the draft as a single undoable edit.
The editor copies the current horizontal position and authoring components.
References to other transient objects are rejected. Physics state, pool
identities and private runtime counters are excluded.

## Connecting an independently built game

The optional `--watch-host` flag trusts future builds at the explicitly
selected executable path. Use it only with a build directory you control.
The editor waits for two stable file observations and an idle, paused scene
at tick zero. It keeps the previous player while it checks that the new one
can open the current draft with the same negotiated capabilities. A trial,
paired session, open workbench or running simulation defers the switch.
Rust still needs a separate build command. This option does not compile code.

Use the same editor executable with `--game-host /absolute/path/to/game_host`
and `--project /path/to/project`. Choose the executable explicitly. A data
manifest does not grant permission to run a binary. A scene-capable session opens paused with
two outliners. **Scene** edits the map, hierarchy and placements. **Live**
inspects the running ECS world. Select multiple rows with **+**. The last
selected row is the parent or layout pivot. The inspector displays mixed
values with an em dash. Undo and redo apply to the active tab. A live
undo stack expires as soon as the simulation advances.

Ironwood also provides viewport picking, group dragging, palette placement
and terrain strokes. Select **Game input** or resume to control the player.
**Save a copy** exports the confirmed scene without runtime changes.
Both processes must use IPC 2. Selection and edits always use the reflected scene tree.

**Workbench** mounts Studio on the acknowledged scene.
Use the content browser, Blueprint tab, material and animation graphs,
physics tools and prefab editor here. Local Play runs Studio's simulation.
Stop it before applying. Use **Apply to game** to submit one transaction
for host validation, then **Save a copy** in the scene view to retain the
scene, imported resources and debug settings. A rejected draft stays open.
The host controls how authored components affect its game.

**Local duel** opens two more game processes, linked over loopback. Select
a seat, resume or step both views and compare state digests. Stop returns to
the original player. Both modes can be opened directly via `--surface`.

See [process protocol and compatibility](../../crates/xrack-game-editor/IPC.md).

### Unsaved game trials

IPC 2 offers **Run in game** inside the workbench. This checks the
active XRack buffer and sends a staged scene to a separate game world.
Set a breakpoint in Blueprint, run, then use **Edit trial**
to inspect or change the actor. Stop to return to the local workspace.
The original player and the scene history stay intact. To keep the changes,
use **Apply to game**, then **Save a copy**. The host decides how to bind
simulation results to its own units. See the
[trial and hot reload contract](../../crates/xrack-game-editor/IPC.md#running-authored-scenes).

**Edit trial** and **Update trial** also support changes to
assets, placements and component membership while paused. Use **Record**
or **Snapshot** before stepping. The arrows navigate recorded states.
**Keep position** and **Keep pose** stage just the chosen values in the
workbench with undo support. See [live simulation](../../crates/xrack-game-editor/IPC.md#live-simulation).

## Embedded game playtests

[Ironwood Studio](../ironwood/README.md#author-a-melee-match-in-xrack-studio)
uses `studio::open_with_playtest` to register a reflected schema, an asset
palette, validation, an embedded `GameViewport` and a standalone launcher.
The editor renders the real player in `player-slot` and optionally another
seat in `observer-slot`. The adapter handles scene input and runtime state.
Only `ViewportEdit::Commit` writes a proposed snapshot through validation
and document history. Stop discards simulation-only changes. Ordinary maps
continue to use Studio's generic player.

`GameProject` selects a level from a versioned `game.json`. Game IDs must
match the compiled host. Levels are local, simple names without path
separators. A manifest never supplies an executable or script to run.

```json
{"version": 1, "game": "ironwood", "entry": "Duskridge", "levels": ["Duskridge", "Forest"]}
```

## Scene authoring and multiplayer preview

| Task | Workflow |
|---|---|
| Retime several tracks | Open **Sequencer → Multi-select**. Drag the ruler to mark an inclusive range and click lane names to toggle camera, transform, clip and event tracks. Move and copy use a signed frame offset. Stretch takes an absolute end frame. A collision or an out-of-range key rejects the entire edit. **Loop range** affects preview only. |
| Build a particle effect | Select a layer in **Particles → Modules**. Choose an operation and press **Add**. Modules evaluate top to bottom. Adding 25 before scaling by 150% gives a different rate than doing it afterwards. Reorder or bypass a module, then apply to commit. Each emitter supports 12 typed operations. The preview and player use the same resolved emitter settings. |
| Paint surface detail | Open **World → Terrain → Paint layer**. Add up to eight layers. Adjust opacity or order, paint with the brush, erase, hide or lock a layer. The top visible layer is composited last. Masks change appearance only. Use the base terrain tools to change traversal. |
| Bind a state to a blend tree | Enable the animation graph, select a state and open **State blend**. Switch the destination with the state button. It retains the draft so it can be applied to several states. **Load** replaces it with the saved target or the default movement mix. Remove a binding before deleting the referenced state. |
| Organize model assets | In the content drawer choose **Multi**. Click cards or select all filtered models. The selection survives searches and includes up to 64 models. Rotate thumbnails, update local favorites or place the selection as one undoable grid around the viewport center. |

### Remote play

Use matching editor builds on both ends. The new wire format sequences client inputs and acknowledges them per controlled actor. Up to 24 commands may be outstanding. An ordinary ground move updates the local presentation immediately. Reconciliation restarts from the confirmed pose and replays unconfirmed moves for at most 8 fixed steps. It never replays skills or executes actor callbacks speculatively. Physics bodies and capsule characters follow the authoritative simulation. Toggle **Movement prediction** in F3 to compare.

**Verify replay** in F3 requests the server's most recent replay window. The server keeps a serialized checkpoint and up to 32 fixed steps of accepted input. For physical scenes the first 160 steps also retain the frame-zero source. An explicit early rollback reconstructs the original body insertion order, contact history and character motion by simulation from that origin. Longer sessions use the rolling checkpoint again. The client restores a separate session and runs the same fixed-step systems through the advertised tick. Only a matching SHA-256 digest of the serialized scene, actor roster, components and registered resources permits replacing the live session. Input acknowledgements advance with that replacement. A mismatch discards the candidate and requests a current snapshot. The initial join, an oversized window or a window without steps uses the ordinary snapshot path. A replay verifies saveable state. GPU history, arbitrary host resources and physics solver caches are outside the digest. It does not prove cross-platform determinism.

Click **Export verified replay** after a successful check. The file stores the accepted input sequence, its starting checkpoint and a local digest at every step. The last digest has been compared with the authority. A second machine with the same project and build can replay the file and report the first divergent tick. Treat recordings as project data because they include the authored scene, logic and gameplay state. Existing files are never overwritten.

```sh
# Record an unattended run from the entry scene, or use the second
# command with a live local server to save its latest verified window.
./editor --project Level.xrgame --check 90 --record-replay local.xrreplay
./editor --project Level.xrgame --join-play 127.0.0.1:7310 --check 48 --record-replay host.xrreplay
./editor --project Level.xrgame --verify-replay host.xrreplay
```

The **Merge by field** action in a shared editing session presents the common, local and remote versions of each conflicting name, position or stable scalar field. Components with structural or list changes are reviewed as a whole. Choose a side for every item, then press **Back up and merge**. The operation validates the result, saves a recovery file and resubmits through the normal server checks. Changed revisions invalidate old choices. Object IDs also identify concurrent additions, removals and parent changes. An edit to a deleted object or two different insertions of the same ID requires a choice for the entire object. A candidate that introduces a cycle, loses a referenced parent, breaks a prefab or changes map dimensions is rejected. Lighting, detail budget, streaming quality, model budgets, material calls and data layers can be reconciled independently. Terrain changes on the same grid merge by height sample, surface cell and mask cell. Conflicting samples are grouped by channel with a preview of up to 12 coordinates. Choosing a side resolves all overlaps for that channel while keeping independent changes from both sides. Incompatible grid dimensions, paint layer structure or simultaneous changes to the remaining shared metadata still require manual reconciliation.

Run the same editor build with a local copy of the same project on each machine. Choose the same entry scene. Use a root-level `spawn` without gravity for each player. The host assigns one free spawn per connection and admits extra clients as spectators, up to 16 connections. Reconnect to claim a newly freed seat. Click the ground to move. Press Q to use a configured skill. Only the server advances time. Local pause, reload and save commands are unavailable in a remote preview.

For a local test, run these commands in separate terminals. The first one stays open.

```sh
bazel run //examples/game-editor:editor -- --project /path/to/project --serve-play 127.0.0.1:7310
bazel run //examples/game-editor:editor -- --project /path/to/project --join-play 127.0.0.1:7310
```

For a headless check append `--check 150` to the client command. For a trusted development LAN, use the host's interface address and specify `--tls-dir` on both sides. Each directory needs the trusted test CA in `ca.pem` and that participant's certificate chain and private key in `cert.pem` and `key.pem`. Keep each key local. The client may pass `--server-name` for a DNS identity on the host certificate. Plaintext connections are restricted to loopback. Use separate certificates and a CA dedicated to trusted project members. The editing server and its account list run separately.

The server sends a scene checkpoint on entry and accepts inputs at 50 Hz. Each tick compares the controlled actors and a rotating window of eight authored objects. The client checks position to 0.001 world units, health, mana, shield, cooldowns, casting, orientation, scale and animation node and time. A mismatch records the frame, actor, field and both values, then requests a fresh checkpoint. The protocol does not compare arbitrary components or synchronize project files. **Multiplayer preview** remains available for controlled UDP latency, packet loss and jitter tests.

Press **F3** in the connected player for round-trip time, P95 and mean absolute jitter over up to 120 echoes. These timings include the application polling intervals. The panel shows received application bytes and can request a new snapshot. **Export CSV** writes up to 1,500 recent step records beside the local scene. A zero in the last column means no discrepancy was found in that sample.

In an editing session, click the room status in the top bar to center the 3D camera on another participant's shared ground cursor. Click again to cycle through peers and return to free navigation. Following moves only the local view and stops when the peer disconnects.

## Object workbench

Use `!` to list native commands registered by the host. For example, `!shift` selects the offset tool. The result opens its parameter page and leaves execution to **Preview** and **Apply**. Search does not install or load native code.

In **Assets**, select a rigid triangle mesh and click **Paging**. The analysis uses the native geometry importer under four budgets. The source wireframe stays visible during preparation. Choose a successful 16 KiB, 128 KiB, 1 MiB or 8 MiB setting to bind all eligible instances of that model in this level. The values apply to vertex buffers per GPU shard. Texture and temporary storage are additional. Use **Reset** to remove the binding. Save the level to include the choice in a desktop export.

The main perspective view mounts a GPU world for each active model and uses the native resident, complete LOD or clustered stream strategy. The loader retains the original representation until its replacement is ready. Animated assets, linked shader graphs and unsupported conversions keep the original model. For a textured mesh or an over-budget mesh with multiple surfaces, import groups up to 32 compatible surface types. Each group keeps a complete fallback and a share of the vertex budget. The albedo adapter accepts opaque, square power-of-two RGBA images through 2048 pixels with UV0 and no out-of-range repeat. It bakes the UV transform and requests virtual tiles from the cooked mip chain on GPU feedback. Unsupported materials or a single invalid group return the whole model to ordinary rendering. No partial replacement is displayed. The 2D view and auxiliary views keep their original paths. Changing the source asset invalidates its prepared copy.

Enable **Voxel GI** for the selected model after choosing a budget. Participating batches share 40 × 20 × 32 grids centered on the orbit target. The finest spacing is 0.5 world units and each coarser level doubles it. Economy, Balanced and High streaming settings use two, three and four levels respectively. Each uses three propagation passes. Grid origins move in whole cells, avoiding continuous re-centering from sub-cell camera motion. They can exchange occupancy outside the current screen. This finite volume is separate from the main viewport's screen-space GI. Add a **SceneLight** component to a scene object to drive point lights from the same pose in both paths. The nearest 127 enabled lights to the view center are used. The GPU batch also has a fixed key light. The material conversion and lighting models may differ from ordinary Model3D rendering.

The content drawer's **Multi** mode counts typed asset references, implicit model slots, prefab definitions and foliage across the open project, including unsaved parked levels. **Unreferenced** filters the results. Dynamic file names assembled by application code are outside the reference index. **Reimport analysis** takes the union of the selected models and models sharing their input files. Review before clicking **Reimport**. If input timestamps or sizes change, repeat the analysis. The batch publishes only after all assets decode and validate.

Search across open levels by entering `/arena` for a level, `#arena 1` for an object, `.Animator` for a component or `@prism` for a model. A result opens the corresponding scene or asset. A component result selects the object and component in its inspector. The workbench checks that the row still resolves before switching.

Use **Quick navigation** to edit six local tool shortcuts. Click a key under **Set tool** to cycle tools. Switch to **Set dock** to pick a docking side, separate window or inherited layout. Shift+F1 through Shift+F6 invoke the slots in the local scene view. They leave numeric camera bookmarks alone. Reset affects only these six bindings.

Click **Workbench** in the status bar or press Cmd/Ctrl+K in a local edit session. Search for a tool or scene object, press Enter to use the first result, or click an entry. Escape closes the workbench. Drag the 3D preview to orbit. The preview shares the editor's GPU renderer.

The second row holds open documents for this scene. Click a document to focus its object or mesh. Click × to close it. Each document remembers its viewing angle. Animation documents also remember the clip, track, axis and cursor position. Pinned documents retain their identities, viewing angles and clip cursors across sessions. Other document state lasts for the current editing session. Revisited tabs restore unapplied changes only when the authored values still match the draft’s baseline.

Use **Left**, **Right**, **Top** or **Bottom** in the document strip to place the workbench on any edge of the scene. Drag the divider to change the split. The edge and divider ratio are stored in local workspace settings and layout presets. Opening the same project restores the edge and ratio when the workbench next opens. **Center** restores the centered overlay. **Float** moves the active document group to a resizable secondary window. Click **Dock** in that window to return to the main view. The document cursor, orbit and editor history belong to the main session. Selecting another object changes the active document. Starting Play closes the asset editor.

Use **New window** in the model preview to pin an asset to its object. Up to two inspectors can be open at once. Each has an independent orbit, clip selection, playback clock and scrubber. Change heading or scale, assign a clip as Idle, or return the object to the dock at the same animation time. The view fits each model to the window so scale changes are most visible in the main scene. Object properties and clip assignments use the regular scene history. Changing levels or entering Play closes these inspectors.

| Tab | Operation |
|---|---|
| Prefab | Focus a member, isolate its linked instance and descendants, compare overrides, or create a named variant. Exit isolation from the status bar. Play still uses the entire scene. |
| Assets | Follow input files through a model to scene and vegetation uses. Open **All references** to locate users. Missing files are marked in the graph. |
| Material | Compare the generated material on a sphere, box or assigned mesh, adjust the key light, inspect WGSL, missing textures and inactive nodes. **Edit material graph** opens the existing graph. Material validation uses the resource loader's shader interface and Naga checks. |
| Instance | Choose a parent, adjust a single channel, compare against the parent and apply the draft to a second object. |
| Particles | Layer emitters on the selected object, preview on the GPU, scrub the timeline and apply the effect. |
| Animation | Choose a glTF clip and a transform channel. Scrub, loop, change speed, or step 1/30 second at a time. The plot connects key values, including scene overrides. It initially selects the component with the largest range. Switch X/Y/Z/W to inspect other components. **Nodes and skeleton** shows the first 512 nodes and labels skin joints. |
| Blend space | Open from the animation preview, map five directional clips and preview the velocity blend. |
| Physics | Preview a box or sphere in green, adjust its radius and restitution, enable gravity and select a joint target. **Apply physics** commits one undoable change. |

### Asset documents and unapplied work

Use **Documents** on the left of the workbench header, or beside the tabs when docked in a narrow panel. Move to the previous or next asset, pin the current document (★), close other clean unpinned documents, or reopen a recently closed document. The reopen history holds up to sixteen documents. Each scene has its own visible tabs. Pinning records the document in local workspace preferences. Closing the workbench updates the pinned cursors. Reopening the project skips removed scenes, actors and meshes. The workspace supports 64 pins.

A dot (●) identifies an unapplied physics, blend, retarget, emitter or material-instance draft. These drafts survive switching documents and reopening the workbench in the same session. Applying a draft writes a single scene transaction. Explicitly discarding it reloads the authored values. The editor blocks closing a pinned or modified tab. If another edit has changed the source values when a tab is revisited, the current scene wins. Save the applied changes before closing the project. The temporary drafts are held in memory.

### From an emitter preview to a scene effect

Select an object and click **FX** in the bottom bar. Start with sparks, add mist, trails or a burst, then select a layer and one of its parameters. Adjust emission, lifetime, delay, size, velocity, gravity, intensity, trail length, seed, color or local position. Disable a layer to isolate the others. Use **Play** or scrub the preview timeline, including the delay before a burst.

**Apply to object** stores the layers in the reflected `ParticleEffect` component as one undoable edit. Remove every layer and apply to remove the component. Apply the draft before saving the project. The preview and the level feed the same emitter settings to `SceneView3D`. The scene limit is 16 enabled emitters and a combined capacity of 8192 particles. Each object can store eight layers and each layer can reserve at most 4096 particles.

### Editing skeletal animation

In the arena template select **#1 spawn → Workbench → Animation**. The included prism has two skinned wings. Click the Left joint in **Skeleton**, select Z, scrub between two existing keys and enter 0.35. **Set key** adds or replaces a key. An empty field samples the whole transform channel at the cursor. Inspect the original motion on a different instance of the same mesh. Use ‹ and › to jump to exact key times, **Delete** to remove the current key, or **Reset all** to remove all animation overrides on this object. Use **Undo** or **Redo** on the animation page for scene history. Close the workbench to save.

These edits affect imported translation, rotation and scale channels. The editor normalizes quaternion rotations after changing a component. Linear and step channels support insertion. Cubic spline edits retain existing tangents and require at least two keys. New cubic keys and morph channel editing are unavailable. The overlay displays up to 128 joints. Clicking a joint selects its first transform channel when one exists.

The reflected `ClipEdits` component stores up to 64 overrides per object using the model key, clip selector, glTF source node, property and time in seconds. A deleted imported key counts towards this limit. Removing a newly authored key frees its slot. Preview, Play and the exported desktop player use the same validated mesh copy. The original glTF stays untouched. If an external tool renumbers nodes, inspect the affected poses before accepting a new source. Rebuilds with missing tracks fail validation.

### Posing a rig

The arena model has a shoulder, a bend joint and a tip for each wing. Select **Idle** and scrub to an interior time. In **Orbit** mode drag to turn the view. Use **Skeleton** to select a joint.

- **FK** rotates the selected joint around a local X, Y or Z axis. Drag horizontally in the preview for positive or negative rotation. Each pixel to the right or up adds one degree.
- **IK** moves the selected end effector in the camera plane. Choose two links. Drag **Left tip** directly, or select the tip and drag the preview background. **Flip bend** changes the analytic solver's pole. A target beyond the reachable annulus clamps to the closest reachable position. Chains of three to eight links use FABRIK with a pinned root and the current bend as the initial pose.
- Drag outside the preview to cancel. Release inside to key all affected local rotations at once. Undo restores the entire previous pose. Missing TRS rotation channels get rest rotations at the beginning and end of the original clip. Authoring requires a nondegenerate chain with positive uniform scale. The saved component contains rotation keys. Solving happens in the editor and the player samples the baked result.

### Constraints and ground contacts

**Bake clip** samples the solver at 30 Hz and at authored joint keys, then writes the clip overrides in one edit. It turns off live solving. Dense samples are stored in bounded pages. Their total limit is 2,048 keys per object, with each page subject to the scene field byte limit. An unsupported spline edit or oversized bake fails before publishing. Reset or undo to return to the original clip.

**Extract root** uses the selected clip on a root actor with one linear or stepped root translation channel. It transfers scaled and rotated XYZ deltas to 30 fps cinematic transform keys and adds a clip at frame zero. The object's clip override holds the root at its initial translation to avoid double displacement. Existing transform or clip tracks block extraction. The operation does not change physics velocities or perform collision-aware movement. Preview the result in the cinematic editor.

Open **Animation → Rig controls**. In the arena example select **Left tip**, choose IK with a chain length of two and click **Ground**. Repeat for **Right tip**. These tips act as stand-ins for two feet. A character model uses its actual foot joints. **Pin** instead stores the current model-space position. **Unpin** removes the selected joint's contacts, limits and incoming or outgoing drivers.

**Set driver** remembers the selected joint. Select a second joint and press **Link rotation** to transfer the local rotation delta relative to each joint's rest pose. Multiple links are evaluated in dependency order. Cycles are rejected. **Limit** bounds the angle from the authored rest orientation. A value of 180 degrees clears that limit.

**Preview IK** previews the current instant. **Bake frame** bakes the solved local rotations as one undoable scene edit and turns off live solving. **Live IK** samples the rendered animation blend at runtime and applies Model3D joint overrides. The reflected ControlRig exposes weights, contact offsets and rotation limits to the existing XRack field bridge. The ground query uses the terrain height field, with a zero-height plane in a flat scene.

The multi-effector solver supports up to 16 targets and 512 participating nodes with positive uniform scale. It rotates subtrees about a fixed root using 24 CCD passes at most. Rotation drivers run after the contact solver and can move a contact. Conflicting targets and joint limits can leave a residual. This solver does not move the pelvis or raycast moving platforms.

### Locomotion blend space

**Physical root motion** and **Motion matching** are optional workflows in the animation rig panel.

* Select an independent root actor with a clip that has nonzero horizontal root translation. **Drive capsule with root motion** samples 64 positions and applies horizontal velocity through the existing character controller every fixed step. The capsule handles collisions. The presentation copy holds horizontal translation at its first value. Height and gravity remain under controller control. Click a ground destination to steer. Disable the drive to return to the original clip. The preview does not replace gravity, patrol, vehicle, terrain or joint solvers. Recreate the sampling after editing the source trajectory.
* Select a clip, choose a reference speed for an in-place clip, and click **Add clip**. The library stores up to 12 clip trajectories. Motion matching searches local velocity, a quarter-cycle lookahead and phase in the pose database, with hysteresis for clip switches. It applies during idle and travel. Explicit per-state bindings take priority over matching. Physical root motion uses its own driving clip. A cinematic section takes precedence over all locomotion choices. For **Analyze feet**, configure one or two ground contact goals, add the required clips and run the analysis. The editor samples the vertical travel of the first two ground joints over each clip and marks its low phase as support. Contact flags restrict pose search. The live solver temporarily holds planted joints in world space. It releases them on lift, a large displacement or a time discontinuity. Re-analyze after changing clips or goals. These labels are estimates and can require manual rig adjustments.

Open **Animation → Blend space**. Select one of the five slots under the viewport and then pick a clip on the left. Drag in the diamond to preview a direction, click **Play** and choose **Apply space**. The same five-sample mixer runs in Play and in the exported player. **Remove blend** restores normal Animator playback.

The sample positions are fixed at center, left, right, forward and back. Each quadrant blends a triangle of three clips using barycentric weights. Inputs beyond the diamond project along their direction onto its edge. The clips play at a shared cycle phase with the center clip as the time reference. **World speed** reads fixed-step displacement along world X and negative Z and uses the full speed in centimeters per second. **Fixed input** uses the stored horizontal and vertical percentages. The reflected numeric fields can be driven by XRack logic. Cast, hurt and fallen states keep the existing state machine playback.

### Free sampling

Switch **Blend space → Free samples** to copy the five directional slots into an editable grid. Move the cursor, click **Add**, then choose its animation from the clip list. Select an existing sample in the horizontal strip to move it to the cursor or remove it. **Reset five** discards the custom grid in the draft. **Apply space** commits the draft to the object.

The grid supports up to 64 distinct integer locations in the range −100 to +100 on each axis. The editor draws the same Delaunay triangles used during Play. A point outside the convex hull samples its closest edge. A line of samples interpolates between adjacent points. A single sample is constant. All clips use the original center clip as the shared phase reference. The runtime caches triangulation by sample positions.

### Masked action layers

Add **AnimationLayers** to a character with an Animator from the component inspector. Add a track, enter a clip selector and choose a joint name or source index such as `#3` to limit its root. For a gesture during casting choose the Cast pose, set duration and fades in simulation ticks, and use Override. For a breathing offset leave the trigger empty and choose Additive. The independent player and Studio sample the same overlay times. Rig constraints use the layered pose when solving hand and foot targets.

### Layered animation blending

Select **#1 spawn → Workbench → Animation → Blend space → Blend tree** in the arena. The initial branch blends idle and travel by speed. Select a clip leaf, choose **Split leaf**, then assign a different clip to one child using the clip list. The left hierarchy and the strip under the preview display each node's share of the final pose. A tree can contain up to 15 nodes, including up to eight clip leaves.

- Click a branch and choose **Change driver** to cycle speed, horizontal, vertical and fixed weight. For a driven branch the two controls change the low and high thresholds by five percentage points. A fixed branch uses one percentage for child B. **Collapse** replaces the branch with its first clip.
- Drag the input pad and play the preview. The tree propagates normalized contributions from parent to children, coalesces repeated clips and phase-aligns each animation to the center clip. In Play, drive the tree with measured speed or choose **Fixed input** to keep the authored pad value. It applies to idle and travel poses.
- **Apply tree** stores the tree in the reflected `BlendSpace` in one document transaction. **Back to space** switches the draft back to its directional or free-sampling points. Apply again to remove the saved tree. Unapplied workbench edits are local to the current draft.

### Blend tree canvas and joint masks

In the blend tree, open **Node canvas**. Branches and clips show their contribution at the current input. Drag cards, change zoom or use **Arrange**. Select a branch, click **Swap branches** and choose another subtree. The graph rejects swapping a node with itself or with an ancestor. Positions and topology are part of the draft.

Use **Mask** to select a skeleton joint or cycle back to full body. The center clip supplies the base pose. All clips from a masked tree affect only the selected joint and its descendants. The workbench and game feed the same subtree selector and normalized clip phases into the renderer. Reimporting a model validates the saved selector. Apply before saving the scene.

Use **Undo** and **Redo** in the node canvas to review the last 32 graph edits for that asset. Node placement, topology, clip assignment, masks and blend parameters are tracked separately from scene history. Moving the input pad is a preview gesture. Applying or discarding the draft clears its private history. Applied work remains undoable from the main scene.

**Balance** cycles through 10, 20 and 40 cm and off. For each weighted contact the solver computes the vertical interval in which the chain can reach its goal. It takes the smallest compatible shift or minimizes the weighted reach error for conflicting goals. The offset affects the displayed model during live play only. The capsule and baked rotation tracks keep their original origins. Support weights combine the active blend clips, with distinct lock and release thresholds to prevent rapid switching.

### Character retargeting

Enable **Root translation** to transfer root translation as well as rotations. The source and target each need a single root translation track. Displacement relative to the first sample uses the median target-to-source length ratio of active mapped non-root bones. The model extent ratio is the fallback if no usable pairs exist. The optional Retarget field `root_scale` sets a fixed ratio between 0.01 and 100. The result blends at normalized clip time with the selected weight. The target root origin and source files are preserved.

Select the destination character, then **Workbench → Animation → Retarget**. Choose a source model on the left, cycle the two clip selectors and preview the result. The **Match joints** command pairs unique exact names first, then handles common exporter prefixes, namespaces and side aliases such as LeftArm and upperarm_l. Ambiguous joints stay unassigned. In the right column select a target joint and use **‹ Source** or **Source ›** to choose its source, including an unassigned slot. Adjust the blend weight and click **Apply mapping**. The source and destination files remain unchanged.

Each Retarget component stores one source asset reference, the source and target clip selectors, up to 64 joint pairs and a weight. A bind-pose basis change transfers local rotation deltas to the destination. By default the target retains its own bone lengths, translation, scale, morph tracks and unmapped rotations. Full-weight stepped tracks preserve their steps. Other tracks are sampled at up to 60 Hz with at most 3,600 intervals. Destination ClipEdits apply after retargeting. The cache observes both imports and the mapping. **Remove mapping** returns to the original animation plus local edits.

### Variant and simulation details

A variant points to an earlier template with the same topology. Applying the base's new defaults propagates through derived templates, retaining variant and per-instance overrides. Entity links compare by template slot. **Restore the base defaults for this variant** removes the variant-level differences and keeps instance overrides. As with instance promotion, a field equal to its parent's old default follows future parent changes.

Select an animation pose button to bind the chosen clip to Animator. If an active MotionGraph has exactly one state for the pose, the same edit updates that state. Resolve ambiguous or missing states in the node editor. The workbench does not modify animation keys in the source file.

A JointLink stores an EntityRef and selects a fixed or spherical joint. The default anchor is the target body's center when the session builds. After applying a joint, close the workbench. In 3D move mode with **Collision** enabled, drag the colored handles on the amber diamond. The scene stores offsets from the target center along world axes in centimeters, with a 10 cm snap interval when snapping is enabled. Release to commit one change or drag out of the viewport to cancel. **Reset anchor** followed by **Apply physics** clears the offsets. Hide colliders to move the object using its regular handles. Both bodies need a collider and at least one must be dynamic. Gravity requires a root object on a flat scene without a conflicting controller. Play reconstructs native joint handles on load. Removing the link from the workbench leaves the colliders intact.

### Repairing a model source

Choose a new file in **Assets** by entering its path, then click **Relink**. This stages the new mesh at the existing logical key. Save to copy the model and dependencies into a fresh project directory and replace the manifest after validation. The previous files remain available. If the original file is already missing and the project cannot open, use the desktop CLI.

```sh
bazel run //examples/game-editor:editor -- --project /path/to/Project.xrgame \
  --repair-model beacon.obj --replacement /path/to/replacement.obj
```

The CLI repair writes the manifest immediately and leaves the scene files unchanged. The replacement and the remaining assets must be loadable. The manifest revision is checked before replacement.

## Level editing

Choose **Tools → Assets** for [cell editing](../../crates/xrack-game-editor/README.md#editing-a-cell)
and [standalone resource editors](../../crates/xrack-game-editor/README.md#standalone-asset-editors).
The [lift plugin](lift_plugin.rs) demonstrates a separately built editor command.

For large authored worlds, see [indexed scene files](../../crates/xrack-game-editor/README.md#indexed-scene-files).
For pivot controls, surface snapping and project-to-project reuse of
`.xrprefab` definitions, see [Studio tools](../../crates/xrack-game-editor/README.md#transform-tools-and-portable-prefabs).

Studio creates [native scenes](../../crates/xrack-game-editor/README.md#native-scenes)
in `.xrscene` files. A new empty level starts with a 3D spawn at the origin.
The Arena and Patrol samples use point placements on a grid. To edit one as
a spatial hierarchy, select a root in 3D and click **3D transform**. Edit the
local axes or drag a handle, save, then reopen the scene to inspect the result.

When launched without a file, the desktop editor opens the project hub if there is no default map or recoverable draft. Projects open in 3D. Use **Files** to open a project folder with `assets.json` and its scene catalog, or open a standalone scene or Tiled point map. Choose an empty, patrol or arena template to create a new project in a fresh directory. **Export project copy** packages the current drafts to another directory and leaves the current editor open. The four most recent locations are kept for the lifetime of the window. Standalone files opened from the file panel must be self-contained. Use the project folder to resolve imported assets.

When switching, choose **Save all and open**, **Discard and open** or **Cancel**. A failed open leaves the previous editor and its undo history available. Save and open first saves the existing project. Discard and open only releases the previous draft after the replacement has passed validation. A standalone map with new models or multiple scenes should be exported to a project first.

### Transaction history and transform tools

Open **Tools** beside Undo and Redo. The independent window follows the active editor scene. It closes on entering Play. The local timeline retains up to 64 edits per scene, with the latest first. Click a row to jump to its document state or **Saved state** to restore a retained save. A new committed edit after a jump discards the redo branch. Switching tabs preserves the separate scene histories. Reopening the project starts new histories.

**Merge steps** takes a name and a starting row. Changes after that row through the current position become a single undoable transaction. A merge cannot cross an intermediate save point. The engine API `History::transaction` validates a draft before publication. `points`, `cursor`, `seek` and `group_since` use opaque history IDs. Closing documents, trimming the history or abandoning a branch invalidates old destinations. File imports and workspace preferences are separate from scene undo.

Under **Transform**, choose world or local axes, enable 0.2× precision dragging, and choose movement, rotation and scale increments. A local X or Z axis follows the selected object's yaw. Y retains the vertical direction. The handle, hit test and drag use the same projected axis. Movement snaps to a map tile or 1, 2, 4, 8, 16 or 32 source pixels. Rotation steps range from 1° to 90° and scale steps from 1% to 50%. With snapping off, use the six buttons to nudge by one map unit. Translation moves selected subtrees together. Rotation and scale edit each selected root in place.

### Independent Details window

Choose **Tools → Object properties**. Search by component name, property path or label. Star individual paths to retain them in the local favorites list. The window follows the selected object and also shows live component fields during Play. Editing runtime values requires pausing and enabling live debugging. A multi-selection edit checks every target and commits the group together. A missing component, read-only field or invalid value aborts the transaction.

A Rust `EditorPlugin` can override `property_editors` to return a static list of `PropertyEditor` descriptors. Each targets a registered component and field and selects a `PropertyControl::Slider`, `Presets`, `Meter` or `Text` widget. Registration rejects conflicting paths and incompatible numeric controls. See the built-in yaw slider and scale presets in [plugins/mod.rs](../../crates/xrack-game-editor/src/desktop/plugins/mod.rs). The host retains validation, undo and permissions.

### Viewport and details

Select an object in the outliner or viewport. In 3D the right panel exposes position, pitch, yaw, roll and uniform scale. Commit a number by leaving the field. X and Z use integer source-map coordinates and Y is the authored elevation above the terrain. The three rotation channels are degrees. Scale is a percentage. Changing position offsets the selected subtrees by the same amount. With multiple objects selected, the dash in a rotation or scale field indicates different values. Setting a value assigns it to every selected object. Invalid edits leave the map unchanged.

| Key | Operation |
|---|---|
| W, E, R | Move, rotate or scale in the 3D viewport |
| F | Focus the selected object in all four views |
| RMB drag in perspective | Look around the current eye position |
| RMB + W/A/S/D, Q/E | Fly forward, left, backward, right, down or up. Release RMB to stop |
| MMB drag, wheel | Pan in the view plane, dolly in perspective or zoom in orthographic. Hold RMB and scroll to change flight speed |
| Ctrl/Cmd+1…4, 1…4, Shift+1…4 | Store, recall or remove a camera bookmark for this scene |
| F2 | Edit the display name in the 3D details panel |
| G | Toggle transform and collider overlays |
| H, Ctrl/Cmd+H | Hide the selected objects or restore hidden objects |
| Ctrl/Cmd+D | Duplicate the active object or graph node |
| F11, Escape | Toggle or leave immersive view |
| Ctrl+Space | Toggle the content drawer |
| Ctrl/Cmd+O, Ctrl/Cmd+N | Choose a project or open the project hub |

Renaming writes the object label and keeps the class and object ID unchanged. The 3D details panel lists attached components. Select one to inspect it.

Hidden objects remain in the outliner and return in Play. Switching scene tabs keeps the edit camera and hidden objects per scene during the session. Use **Content browser** for mesh, placeable and prefab cards. Filter by category, type a name, then drag a card onto the visible part of the viewport or choose **Place** and click a point. The 3D placement ray uses the current camera and samples terrain elevation. The drawer previews the selected mesh. Use **Locate usage** to select its users in the current scene. **Apply to selection** assigns the mesh to the selection.

### Viewport layouts and camera tracks

Enable tabbed docking and click the diagonal arrow in a group to move its active tab into a movable group above the viewport. Drag more tabs onto its strip. Drag its title to reposition it or the bottom edge to resize it. The two title buttons dock the active tab left or right. The workspace layout stores size and relative position. This group shares the live panel instances with the four side groups. Independent asset windows are still available.

Move at least two tabs into the floating group. Use **Columns** or **Rows** to split the selected tab from its current leaf. Select a different tab and repeat to nest splits. The + and − buttons adjust the active leaf's parent split in five percentage point increments. **Merge** returns the group to one tab stack. Moving the last tab out of a leaf collapses that branch. If the viewport is too small, only the active tab is shown until the split can fit again. Splits and relative sizing are part of the local layout.

**Layout** offers level editing, four views, content editing and a wide viewport. Toggle the outliner and details panel independently, resize the dividers, then save up to 12 named arrangements in the local workspace. **Defaults** keeps your saved layouts. See [personal workspaces and the property inspector](../../crates/xrack-game-editor/README.md#personal-workspaces) for the return point, window visibility and multi-selection editing. **Pin left** in the content drawer replaces the outliner with a searchable shelf. **Outliner** switches back.

In 3D, **Quad** shows the main camera plus top (XZ), front (XY) and side (ZY) orthographic views. The selection is shared. Drag an object in an auxiliary view to translate it in that plane. Release inside to commit one undo step or outside to cancel. In the side and front views, vertical movement adjusts authored elevation. Pan with RMB or MMB and zoom with the wheel. The grid and ruler follow zoom and pan. **G** hides the guides. Place assets in the main view. Terrain mode, immersive mode, camera tracks and Play use one view.

Choose **View → Camera track** for a local camera preview. Set the first view, click **＋ Keyframe**, scrub to a later time, adjust the camera and record another key. Click **Play** to play between the first and last key or pause. At a key, use the left or right arrow to move one frame or Shift+arrow to jump to the previous or next key. Click the curve button to cycle the outgoing segment between smooth, linear and cut. A change of projection always cuts. **Reset view** or Escape returns to the opening view. **×** keeps the current view. Neither operation discards saved keys.

Each scene has four bookmarks and one ten-second track at 30 frames per second, with up to 64 keys. The track only previews the editor camera. It does not simulate gameplay or export a cutscene. Layouts, favorites, bookmarks and tracks share the workspace layout file, outside map history and exported game content. The editor also reads the old split-only layout format. If another window has changed the settings, reopen the project before editing them again.

### Scene sequencer

Select an actor transform lane and click **Property track**. Cycle through yaw in degrees, scale in percent, light power in hundredths, radius in centimetres, and red, green, blue and alpha from 0 to 255. Enter an integer and set a key. Light channels require `SceneLight`. Each lane has its own interpolation and shares the actor mute switch. Delete its last key to restore the live value. These eight built-in channels affect presentation only. Use **Bind** to drive a [reflected component field](#reflected-properties-and-local-clocks) during simulation.

Open **3D Edit → View → Sequencer**. The sequencer uses 30 frames per second. The camera follows scene time. During Play, each actor's transform, clip, event, scalar and reflected property tracks follow its local clock. It starts with ten seconds. Adjust the range in one-second increments up to ten minutes. Shortening the range fails if it would cut off a key. The timeline is stored in the scene and travels with export and packaging. The original **Camera track** remains a local camera sketch. **Import camera** copies that sketch into an empty scene camera track.

- Choose the camera lane, orbit or move the camera and click **Set key**. Use **Smooth**, **Linear** or **Switch** for the outgoing interval. Projection changes cut between shots.
- The strip under the lanes lists shots in camera-key order. Click a shot to seek to its first frame. In the camera inspector, enter its name and duration in frames, then choose **Apply**. Each shot ends one frame before the next key. The last includes the final frame. For instance, keys at 0 and 30 make the first shot 30 frames long.
- **Earlier**, **Later** and **Duplicate** work on the whole shot, including its duration and outgoing curve. Length changes shift subsequent camera keys and the end of the film. Actor movement, animation and cue times stay fixed. An edit that would trim an actor key or clip is rejected in full. Use **Multi-select** for edits across tracks.
- **Play shot** previews only the selected interval, even with looping enabled. **Set key** inside a shot starts a new one. **Update key** preserves its name. Use **Switch** on the outgoing key for a hard cut.
- Select an object in the outliner and click **＋ Selected object tracks**. This captures an initial transform and adds clip and event lanes for the same stable object ID. Select additional objects to stage them together. **Mute** suppresses all lanes on this actor. Removing a group leaves the scene object intact.
- Click a lane or scrub the ruler. The transform fields use absolute 3D coordinates, heading in degrees, scale in percent and visibility. Heading follows the shortest turn. Visibility holds until the next key. A clip section starts at its key and can fade from the preceding clip over the specified frame count. The workbench lists available glTF clip names.
- Use **‹** and **›** to jump between keys on the current lane. Move the key one frame with **−1** or **+1**, or delete it. Moves onto another key fail. Edits use the shared scene undo history.
- Click **Play on start** to enable playback in Play and the exported player. This is presentation animation. Physics, AI and the underlying transforms keep running independently. Before the first key and after the inclusive last frame, playback falls back to the game's presentation. **Loop** starts over at frame zero. Scene objects with tracks stay resident in streamed packages.

A numeric event key sends the registered Appearance event `scene-cue(code: int)` to that object at the first fixed step crossing its frame. Preview and scrubbing are silent. Saving and restoring does not replay an already delivered key. Add a normal XRack signal and slot after the tick function to receive these cues.

```xr
signal scene-cue(code: int);
on root.scene-cue(code) => {
    root.tilt.emit(code, 0);
}
```

### Docking and extra windows

Open **Layout → Enable docking**. The left and right groups initially contain **Outliner / Content** and **Details / Material** respectively. Click a tab to activate it. Drag a tab to either header to move or reorder it, including into an empty group. The drop point chooses the insertion position. The group dividers still resize the viewport. Switching tabs keeps the same underlying tree and inspector. Layout slots store group order, active panels and divider sizes. **Disable docking** returns to the standard two sidebars. Play and shared editing use the standard sidebars.

Click **Float** in the content shelf for an independent content window sharing the main window’s filter and selection. **Place in main view** arms placement in the main viewport. Use **Float** on the material tab or **Preview window** in the material editor for a separate, rotatable preview. The existing diagnostic window can stay open as well. These are native secondary windows. Their screen positions are not part of the saved layout. Each sidebar supports an upper and lower tab group. Use **⊟** next to a group with multiple tabs to move its active panel below. Drag the horizontal handle to resize. Drag tabs between all four groups or use **↑** to move a lower tab up. Empty groups collapse. The editor restores panel order, selection and the two split ratios from workspace preferences. These changes leave the scene clean.

### Reflected properties and local clocks

Select an actor with an **Appearance** component. In **Sequencer**, add its actor track, enter `Appearance.pitch` and click **Bind**. At frame 0 the first key captures the component value. Move to frame 30, enter `80` and record. With an initial pitch of 0 and a linear curve, frame 15 displays 40 degrees. Close the sequencer to see the original pose. Enable autoplay to write the sampled fields during Play.

A track targets one writable reflected field on a registered actor component. Use the exact inspector field path, including any list indices. Numbers support linear, smooth and cut interpolation. Integers round to the nearest value. Boolean and text keys require cuts. The viewport previews Appearance and SceneLight fields where the component controls the pose or light. The scalar editor shows the sample for other fields. Invalid edits leave the document unchanged. A runtime sample validates the entire batch before changing live fields. Up to 64 field lanes share the actor's key budget. Rust tools can use [ActorTrack::preview](../../crates/xrack-game/src/view/cinematic.rs) on a reflected value without creating an ECS world.

For example, given a track with `Appearance.pitch` keys of 0 and 80 at frames 0 and 30, an inspector can sample the midpoint without running gameplay.

```rust
use xrack_game::{play::Appearance, view::cinematic::ActorTrack};

fn inspect_midpoint(track: &ActorTrack, original: &Appearance) -> std::io::Result<i32> {
    let preview = track.preview("Appearance", original, 15.0)?;
    Ok(preview.pitch) // 40 for a linear segment
}
```

Attach `TimeDomain` to a placed actor to control it and its descendants. Set `percent` to 50 for half speed, or toggle `paused` to retain the fractional remainder. A second inherited 50% domain advances once every four world steps. `Always` follows the world, `WhenParentPaused` advances only while its parent domain is paused, and `Disabled` stops processing. A slow clock skipping a pulse does not count as a pause. Saving a checkpoint preserves each domain's tick and remainder.

Local clocks drive actor ticks, timers, flipbooks, animator updates, reflected field playback and participating movement and combat systems. Use `LocalStep::active(world, entity)` and `LocalStep::frame(world, entity, world_tick)` in custom systems. Global pause stops the fixed-step driver, including Always domains. The shared physics simulation and external signals continue while a subtree is paused. Actor cues wait for a local frame crossing, even when the global camera keeps moving. Set `percent` from 0 to 400. At 150%, two host ticks produce one local step followed by two. At 250%, the sequence is two, three, two, three. Children consume the pulses their parent actually produced. Each domain caps the composed work at eight local steps per host tick. Whole steps beyond that budget are discarded and the fractional remainder survives.

A script's `tick` receives each local frame in order. Timers and flipbooks consume the elapsed local steps together. A rendered frame displays the final sampled property values. Input, network messages and the global ECS schedule still run once per world tick. For custom systems use `LocalStep::count(world, entity)` to get the number of due steps. `LocalStep::active` alone only answers whether any work is due.

### Independent game worlds

To run the same arena twice with isolated AI, scripts, events and ECS schedules, use [WorldSet](../../docs/game-development.md#run-independent-game-worlds). The [headless example](independent_worlds.rs) pauses one arena and unloads the other into a checkpoint. Both can reuse the same actor IDs.

```sh
bazel run //examples/game-editor:independent_worlds
```

Run `bazel run //examples/game-editor:world_views -- --actors 10000 --workers 4` to display four GPU scenes together. Pause an individual panel and check that the other three keep advancing. See [parallel worlds and GPU viewports](../../docs/game-development.md#parallel-worlds-and-gpu-viewports) for the benchmark, budgets and readback tests.

### Independent physics spaces

Use `PhysicsSpace` to let a group of bodies fall, collide or pause independently of the main arena. The component is available through the same registry as `TimeDomain`. A zero `owner` creates a new world. Its descendants inherit membership until another explicit space is encountered. A nonzero `owner` joins an existing owner using its stable object ID. This allows dynamic bodies to remain scene roots.

For example, place an empty object with ID 7. Add the following component records to it.

```json
{
  "TimeDomain": { "percent": "150", "paused": "false" },
  "PhysicsSpace": { "owner": "0", "gravity_percent": "100" }
}
```

On a separate root object add `PhysicsSpace` with `owner` set to `7`. Add a Motion component with gravity enabled to make it fall. A floor in the default world cannot stop it. Give the floor its own collider and the same owner to let the two objects interact. Toggle the owner's `TimeDomain.paused` to freeze its solver. Changing the owner's `gravity_percent` scales 3D gravity between −400 and 400 percent. Negative values reverse gravity. Planar bodies retain their individual gravity settings.

Each space maintains its own 3D and planar simulation, contact pairs and constraints. Joints must stay within one space. A link must point directly to an owner. The scene's built-in ground belongs to the default world. Linked roots share physics time, while their ordinary script clocks still follow the scene hierarchy. A physics space does not isolate gameplay messages, AI target selection or the camera clock. The [scene regression](../../crates/xrack-game/src/play/tests.rs) compares independent falling bodies before and after a checkpoint.

### Animate a project HUD

The [sample HUD](samples/ui/hud.xr) draws a line below the menu title. [hud.timeline.json](samples/ui/hud.timeline.json) grows that line from 20 to 120 logical pixels over one second and changes its color. Put both files beside each other in `ui/` and keep the translations in `ui/i18n/`. When `play.json` names `ui/hud.xr`, Studio and the project player look for the optional sibling `ui/hud.timeline.json`. The sidecar is included in the interface export. Malformed tracks, unknown inputs and writes to game-owned fields such as `gold` fail project validation.

Each track is named after an `in` or `in-out` scalar on the root component. The keys are frame numbers at 30 fps. Key values use the declared types `Int`, `Float`, `Length`, `Percent`, `Color`, `Bool` or `String`. Lengths are logical pixels, percentages are ratios, and colors are packed RGBA integers. Use `Cut` for strings and booleans. Numeric values and colors also support `Smooth` and `Linear`. Before the first key the input is untouched. After the last key it holds the final value. The HUD clock follows simulation time, including pause and checkpoint restore.

An application can use the same API directly with generated Rust or an interpreter instance. The host controls playback and can seek in either direction.

```rust
use xrack_game::view::{CameraCurve, ui_timeline::UiTimeline};
use xrack_runtime::{Component, Length, Value};

fn animate_line(hud: &mut dyn Component) -> std::io::Result<()> {
    let mut timeline = UiTimeline::default();
    timeline.key("reveal", 0, Value::Length(Length(20.)), CameraCurve::Linear)?;
    timeline.key("reveal", 30, Value::Length(Length(120.)), CameraCurve::Linear)?;
    timeline.validate_for(hud)?;
    timeline.seek(hud, 15.)?; // 70 logical pixels
    Ok(())
}
```

A seek checks the active inputs before changing them and skips equal values. A write uses the normal host setter and follows its binding semantics. Keep track targets distinct if several public properties alias the same storage.

### Importing and locating assets

In **Workbench → Assets**, select a model and choose **Analyze shared inputs**. The impact list includes every model sharing a declared source, the distinct input count, missing files and references across scene tabs. **Reimport** decodes the candidate on the shared asset pool. It compares the reviewed file timestamps and sizes, rechecks the asset database and validates animation references across the project. If a source changes, a model fails to load or validation fails, the previous models remain active. Review again after fixing the files. Save the project to publish the new revisions and copied dependencies under the same keys.

Local Studio projects watch assets by default. Toggle **Watch** in Files. A standalone scene requires opting in. Studio waits for two matching polls, follows reverse dependencies, and decodes affected models, PNG textures and sound clips on a worker. Replacing an OBJ material or a glTF buffer inside the project updates the dependency list, including during local Play. If a referenced file is missing, creating it in an existing directory retries the import. Failed or stale batches leave the previous assets in use. A successful sound replacement resets the local audio mixer.

A live refresh stages local input changes in memory. Stop Play and save the project to publish the new dependencies and fingerprints to `assets.json` in place. The original source paths remain intact. If a file changed again after the preview, save waits for a successful reimport. If another editor changed the manifest, the existing manifest lock rejects the save. Studio defers external map and prefab refresh during Play. An unsaved map stays in the editor when its file changes on disk.

**Content browser → Import folder** scans subdirectories for OBJ, GLB, glTF,
PNG and WAV. [Trusted converters](../../docs/game-workflows.md#import-an-animated-model) can add FBX, Blender and custom formats on the same cancellable worker. To limit the scan, select **Models**, **Images** or **Sounds**
first. Hidden entries, symlinks and previously registered primary inputs are
skipped. Select individual files for host-provided converters. These run on
the UI thread. Directory scanning and decoding run on the shared Tokio pool.

A batch publishes together. Canceling discards the pending result and the
worker stops between files. A bad dependency, unreadable image or invalid
sound leaves the library unchanged. **Save all** copies sources into the
project. Keep the original files until saving succeeds.

Use **Favorites** to pin a resource to the favorites filter. **References** lists source files, dependency usage counts and the objects using a resource in every open project scene, including unsaved drafts. Select a row to switch to its scene and focus the object. Prefab identities are scene-local. **Locate usage** selects all users in the current scene.

### Landscape mode

Choose **World → Terrain** in the level toolbar. The first click on a flat map creates a height field. On an existing terrain, select raise, lower, smooth or flatten. The flatten height comes from the start of the stroke. Painting assigns grass, earth, rock, road, water or bridge cells. Water and rock are also used by the existing play-mode navigation mask.

Use the right panel to set the radius in terrain cells, the vertical change in centimeters or the optional half-turn symmetry. A drag previews a freehand path. Release inside the level to apply it. Overlapping segments in a single stroke affect a vertex only once. Release outside to cancel. One stroke corresponds to one undo step. The ring shows the approximate footprint at the camera center scale. Placement and brush endpoints intersect the actual height triangles, including their internal diagonal. Stop Play or leave a shared session to edit terrain.

The tools above the viewport share the same path. **Ramp** interpolates between the two endpoint heights by distance along the path. **Steps** quantizes the terrain using the height step. **Noise** uses the displayed seed. Raise **Hardness** to widen the area receiving full strength before the edge falloff.

### Paint a map in 2D

Open a complete local level in **2D Layout** and choose **Tiles**. Cycle the material button to grass, soil, rock, road, water or bridge. Drag **Paint** for a continuous stroke, **Box** for a filled rectangle, or use **Fill** for the four-connected region containing the first cell. Dragging outside the map cancels the operation. The navigation toggle shows water and rock in red, walkable ground in green. It describes base ground admission. A physics obstacle can still block a walkable cell.

A first edit uses the map's cell counts. On an existing height field, the brush uses the authored resolution and preserves elevation and overlay masks. Each gesture enters history once, including the automatic removal of decorative plants from newly paved or flooded tiles. Switch to **3D Edit** to inspect elevation and material overlays. This workflow edits native terrain. Use the [Tiled importer](../../docs/editor.md#import-tiled-maps) to bring in a separate Tiled asset.

### Set up an atlas and animated actors

1. Choose **2D Layout → Tiles → Atlas → Import PNG**. The PNG enters the project manifest. The art panel can also open an existing asset from **Content browser → Images**. Drop the image on a character to edit its sprite, or on empty ground to edit tile artwork. A drop opens a draft. **Apply** commits it as one undoable change.
2. Enter columns, rows, symmetric outer margin and gap in image pixels. The remaining pixels must divide evenly. Click a frame or enter a zero-based index. For [the existing runner sheet](../beacon-relay/runner-atlas.png), use 3 columns and 2 rows. Each frame is 16 × 20 pixels.
3. On **Tiles**, choose a surface and set its default frame. The first assignment initializes the six surfaces from consecutive frames, wrapping if needed. Choose **Connect** and select edges and diagonals. Set 0 matches only the same surface. Give grass and road the same positive Set ID (1–255) to connect their artwork while retaining distinct traversal rules. The mask uses N, E, S, W, NE, SE, SW, NW in bit order from 1 to 128. A matching diagonal rule wins, then the four-edge rule, then the default. For example, a fully surrounded tile tries 255, then 15. Edges never wrap around the grid. **Remove** clears one saved rule. **Unlink sheet** removes the scene's artwork and keeps the grid.
4. For an animated water or road tile, set **Frames** and **Ticks / frame**. Ticks run at 50 Hz. Five ticks per frame gives ten frames per second. **Play in 2D** makes the flat view the runtime presentation. Switch to **Play in 3D** to retain the tile editor and use a spatial viewport in the player.
5. Choose a scene object in the Outliner, then **Actor sprite**. Select the runner PNG, set the grid to 3 × 2, the first frame to 0 and the length to 6. Select loop, once or ping pong. **Mirror** flips horizontally. Select **Follow** to create a `CameraTarget2D`. Choose a zoom from 100% to 800%. At 100% the camera covers the viewport and clamps to the map edges. In Play, **Full map** switches to an overview. The portable player calls this button **Map**.
6. Choose **Apply**, close the panel and **Save all**. Use **Play** to run against a private game world. The image and animation phase survive a checkpoint. When several cameras are enabled, the highest priority wins. The lowest placement ID breaks ties. Adjust priority, offsets, sprite width, vertical anchor and draw layer through the component inspector.

### Paint mixed terrain and weighted variants

Open **Tiles**, apply the image grid and choose the surface. Select **Patterns**. The center cell shows the surface being edited. The other eight cells represent its neighbors.

1. Click a neighbor to cycle through Any, Linked, Separate and the six named surfaces. For a shoreline corner, set north to Water and east to Road. Linked includes surfaces that share the same positive terrain set ID.
2. Pick the first image on the sheet, set its frame count and timing, and enter a weight. Choose **+ Variant**, then pick another image. Weights of 3 and 1 give the first variant three times the probability of the second. Edit the seed to change the deterministic distribution.
3. Choose **+ Rule** to add a different neighborhood. Use the arrows to move specific rules ahead of general ones. A rule with all cells set to Any matches every cell of this surface.
4. **Apply rule** commits the ordered set in one undoable edit. **Delete rule** commits the draft without the selected rule. **‹ Tiles** leaves without applying the draft. Save the project to persist the edit.

Use `Tile.patterns` from Rust or in a scene record to author the same rules. The first matching pattern wins. Each rule may require connected bits, disconnected bits and specific neighboring surfaces. For example, this pattern on Grass draws one of two shore tiles when water lies to the north and a road lies to the east.

```json
{
  "neighbors": { "1": "water", "2": "road" },
  "variants": [
    { "strip": { "first": 10 }, "weight": 3 },
    { "strip": { "first": 11 }, "weight": 1 }
  ],
  "seed": 17
}
```

The choice uses grid coordinates and the seed, so scrolling and animation do not reshuffle the artwork. The usual diagonal, edge and fallback rules still apply where no pattern matches. A pattern accepts up to 16 positive weights. To infer patterns, call `TileSet::learn_patterns(&terrain, Surface::Grass, &examples)` with one optional strip per cell in row-major order. It replaces that surface's patterns after validation and uses the example frequencies as weights. See the [round-trip test](../../crates/xrack-game/src/atlas/tests.rs).

Use **Save preset** on the Tiles or Actor sprite tab to create a new
`.xratlas` from the applied settings. In another level, import the same PNG
key and choose **Load preset** on the matching tab. This copies a tileset or
a sprite into that level as a single undoable edit. A sprite preset omits
the elapsed playback time, pause state and camera. Preset files hold
logical image keys. They never supply a file to import automatically.

### Name and preview sprite actions

Select an actor with an applied sprite and open **Atlas → Actor sprite →
Clips**. A clip owns a unique name, a start frame, a length, the number
of simulation ticks per frame and a playback mode. Up to 32 clips share
the actor's image and grid. Names are case sensitive and can use up to 64
UTF-8 bytes. Changing the grid revalidates every clip on the sheet.

After applying a clip, click **Edit frames**. Select a thumbnail or step
with the arrows. The first thumbnail is frame 1 and the first atlas cell
is cell 0. Change the cell, hold length and optional event marker. The
playback speed applies to the actor. Use a negative percentage to reverse
the clip. **Preview clip** plays a detached copy with the draft values.
Pause to inspect the current image. **Apply changes** commits the edit
before switching frames. **Reset frame** clears the override. Undo and
redo restore the whole edit together.

Try a three-frame `Swing`. Put `Strike` on the second frame for four
ticks and `Recover` on the last frame. Attach `Appearance`, `Area2D` and
[markers.xr](samples/markers.xr). The [frame marker ports](../../docs/game-development.md#frame-timing-and-markers)
let the script monitor contacts only during that part of the swing. The
preview never dispatches a contact or sound to your live level.

Choose **New clip** and define `Idle` and `Cast`. For example, use frames
0–2 on a loop for `Idle`, then 3–5 in one-shot mode for `Cast`. Choose
**On start** to set initial playback. Removing the initial clip restores
the base strip. The sprite preset contains both the base strip and the
named clips. Reapplying a sprite preset starts at tick zero.

Use [the clips example](samples/clips.xr) as an actor script. Its first
tick requests `Cast`. The completion signal returns to `Idle`. The loop
signal coalesces crossed cycles into one count during a reduced update.
With **Follow pose** enabled, the existing `Animator` also selects a
matching clip when the actor switches between idle, travel, cast, hurt
and fallen poses. The option adds an Animator with default names if
needed. A missing optional pose leaves the currently playing clip alone.
The initially selected clip wins until the first pose transition.
Use a matching Idle clip and leave **On start** off for automatic startup.

### Paint independent art layers

1. Open **2D Layout → Tiles → Layers**. The bottom row selects the ground or an art layer. Choose **New layer** to start another one. A layer ID must be unique and contain no spaces.
2. Choose a PNG and grid. Click the tile, choose **Above actors** for roofs or **Below actors** for footprints. Set the opacity and draw order. **Apply** saves the setup and selects the brush. Layers can use different images.
3. Paint, draw a box or flood fill. Use **Rotate 90°**, **Flip** and **Erase** in the lower toolbar. The eight orientations use the same transforms as [TileMap2D](../../docs/controls.md). Flood fill stops at a different frame or orientation. Each gesture can be undone.
4. Reopen the layer, switch its visibility or lock it, and apply. Hidden and locked layers cannot be painted. Earlier entries in the same plane draw first. **References** can jump from an image to its layers, including those in other levels.

Each map supports up to eight art layers. Layers share the terrain dimensions.
Each cell is empty or a frame from 0 through 4095 within the chosen grid.
A collision-free decorative canopy can cover an actor. Use the ground
palette for traversal changes.

### Attach a sound to a scene object

Open **Content browser → Sounds → Import WAV**. Select a clip to inspect the
waveform, duration and references. **Listen** auditions it. Select an actor
and choose **Attach**, or drag the clip onto a sprite or object. The inspector
opens the actor's `SoundSource`. Replacing a clip resets the cursor and
keeps its bus, gain, spatial settings and playback flags.

Set **Playing** for an automatic start. Enable **Looping** for ambience.
Turn off **Spatial** for stereo music. Positional sound uses the inherited
world pose, gain, range in centimeters and authored obstruction percentage.
An enabled `SoundListener` with higher priority wins. Ties use the lowest
placement ID. With no listener, the camera target, spawn or world origin
provides the listening position. A listener's local X axis points right.
Use [the mixer](../../crates/xrack-game-editor/README.md#audio-mixer) to
configure the four buses.

Studio imports local WAVs without a fixed duration or bank-size cutoff.
The editor keeps the first second of each clip in memory. Longer clips
use temporary stereo PCM storage (about 384 kB per second at 48 kHz)
and a sliding window for playback. Allow free space for this cache.
The optional release input budget still counts every source byte.
Use **Save all** to persist references and
sources, then verify the [installed scene soundtrack](../../docs/game-readiness.md#render-scene-audio).
Decoder and native output errors are separate. Hosts can inspect
`Session::audio_error` without interrupting simulation.

### Movement and rendering

Tile connections do not change collision. Single-actor move orders use the base surfaces,
the actor's collider radius when present, and swept segment checks. An unreachable order
preserves the previous destination. A group order uses the existing squad navigator.
Scripted velocity, rigid bodies and patrols each retain their own movement rules.

The editor and portable host both use [board.xr](../../crates/xrack-game-editor/ui/studio/board.xr).
It contains native `TileMap2D`, `Sprite2D` and `Camera2D` controls. A scene has one
base tileset. A sprite may use a different PNG. The texture key is a logical reference
such as `runner-atlas.png.xrtex`. **References** lists the levels and actors using the
selected image. Reimport refuses an incompatible slice before replacing the live artwork.

### Grade a road

Open **Terrain → Grade road**. Drag a route with two distinct endpoints. The brush grades the core along the total path length between the original endpoint heights. The radius includes the shoulders. Hardness sets the paved fraction between 50 and 95 percent. The grade control limits rise per 100 horizontal units. An excessive grade rejects the complete stroke before painting. Undo restores both heights and surface types. Add Junction lanes separately to control vehicle routes and right of way.

### Foliage and world partitions

Open **World → Foliage** in a local project. Pick fir, broadleaf, grass or rock. Click or drag a freehand path, then release in the viewport to commit one undoable stroke. Release outside to cancel. Hold Shift or select **Erase** to erase the selected family or palette. In the viewport toolbar, **Single species** cycles through a single family, mixed forest, grass with rocks, and all four families. Minimum and maximum elevation use centimeters. Reset both limits with **Reset elevation**. A mixed stroke applies atomically. The radius is in source-map units. The seeded distribution, density, size, maximum slope and optional half-turn symmetry control placement. Repeating the same stroke does not stack identical instances. New vegetation avoids water, roads and bridges, and only rocks can be painted on rock surfaces. On terrain edits placement height follows the height field. Existing vegetation is retained when surface types change.

The model button cycles through the project meshes for the current family. **Reset** returns to its procedural mesh. Overrides affect the full-detail instances of that family across the entire scene. Simplified and distant geometry still use the family silhouette. The reference viewer counts these mesh bindings separately from scene objects.

Use **World → Cells** to inspect 128 × 128 source-unit cells. The blue dot marks the camera cell. Each tile lists actor and vegetation counts. On large maps one tile summarizes multiple cells, and the header shows its size. Click or drag across the grid to select a rectangle.

- **Load selection** isolates the selection. **Exclude selection** displays the other cells. Each replaces the current filter. **Load all** clears it.
- **Focus selection** centers the viewports. **Follow camera** tracks the camera ground target with a configurable neighborhood. **Distant foliage proxy** toggles simplified vegetation outside the filter.
- These filters belong to the scene tab for the current editing session. The outliner, source documents and simulation remain complete. An editor filter does not suspend actors or unload their component data.
- In Play, the first spawn actor drives vegetation residency. Full-detail meshes are used in the closest 3 × 3 cells, simplified meshes in the next ring, and small cluster proxies elsewhere. Rendering uses shared GPU instance tables with at most 4096 placements per batch. Decorative instances have no gameplay entity or collider. Use a scene object for interactive trees or physical obstacles.

Portable projects store up to 32,768 decorative instances and 8192 occupied vegetation cells per map, subject to the native scene file size limit. **--bundle** writes a directory of cell offsets and proxies into each populated level and packs its detail pages in a sibling `.xrf` file. Keep it with the map. The bundled player uses the shared Tokio asset pool, up to three concurrent cell reads and a 512 KiB page cache. A pending or damaged cell keeps its proxy. A failed checksum is reported independently of healthy cells. Opening a bundle for editing or running **--check** reads all its foliage pages and validates their contents. The height and surface grids stay resident for collision, pathfinding and exact object elevations.

### Named region sets

1. In **World → Cells**, drag a rectangle. Open **Regions**, type a unique name of up to twelve characters and choose **Save selection**. Return to the grid to add another. Each scene has four local slots.
2. Toggle membership on individual rows. **Load group only** shows the union of the checked rectangles. **Exclude group** shows its complement. Object and foliage counts include each placement once even where rectangles overlap. Filtering also limits vegetation painting and erasing.
3. **Find** restores a rectangle for focus or editing. Draw a new rectangle and use **Update range** to replace a saved extent. Removing a bookmark preserves the level contents. With no active rectangles, an applied group filter resets to **Load all**.
4. The workspace restores names, extents and membership. Reapply the desired filter after reopening. Play and export use the complete scene. On a resized map, update or remove any out-of-bounds bookmark before using its group.

Details shows a mixed-value indicator if selected objects disagree. **Copy value** stores a single unambiguous value in the editor. **Paste value** applies it to the same component and field path on the new selection. **Reset to default** resolves each selected object's own prefab defaults or registered defaults in one transaction. Reset and paste respect read-only state and do not create missing components.

### Data layers and composed sublevels

Open **Tools → Data layer**. A layer stores object IDs in the scene. Create one from the selection and add or remove members. Click a member to focus it. Visibility and solo mode are local to the current editor session. Hidden objects are excluded from drawing and hit testing. The layer controls leave the game simulation complete.

For a sublevel, select another scene, give the new layer a name and enter integer X/Z offsets in source-map units. **Import sublevel** imports actor snapshots, reflected entity references, material call metadata, labels and hierarchy. Sublevels can themselves reference other scenes. The editor resolves descendants before parents and rejects missing sources and cycles.

**Analyze dependencies** previews dependencies from the active scene. A star marks a candidate with changes. **Refresh dependencies** rechecks scene revisions and validates the candidates before committing a transaction to each affected scene. If an edit invalidated the preview, analyze again. Undo is per scene. Use **Save all** to persist the complete chain.

**Refresh objects** refreshes just the selected sublevel and its upstream sources. Stable destination IDs preserve external references. Relative moves applied after import survive subsequent refreshes. Choose **Reset offsets** to reset the position overrides. Older maps establish a position baseline on their first refresh. Refresh replaces other member edits with authored values. **Detach sublevel** or deleting the layer keeps the actors. Terrain, world settings, foliage, prefab definitions and cinematics stay in their own scenes.

In an online scene use **Areas** to reserve the 128-unit cells of the selection for 60 seconds. Each editor can hold up to 64 cells. Renew or release the complete set. The panel distinguishes a pending request, expiry, permission errors and a conflicting selection. The server enforces ownership on point creation, deletion, renaming, component and hierarchy edits, layer memberships and movement into or out of a reserved cell. Disconnect and timeout release the reservation. A refused reservation leaves the other editor's ownership unchanged. This is an object-editing lock, separate from asset reservations.

### Partitioned Play and static actors

Static pages retain model keys, tint and orientation in addition to the quantized footprints. Eligible rigid meshes are grouped into material-preserving GPU instance tables with their original UV sets. The coarsest authored single-mesh LOD is preferred. A static mesh without LODs must have at most 2,048 triangles. Larger or incompatible assets can use the cooked silhouette proxy. Multiple different materials are not merged into a new texture atlas. A mounted page replaces all its proxies at once. Older directories without these bindings retain their original fallback.

The budget button beside the quality control cycles 512 KiB, 4 MiB, 16 MiB and 48 MiB. Detail admission uses page byte length, expanded terrain vertices and an estimated actor charge. Nearest pages have priority. **Deferred** counts requests that do not fit. **Loading** counts admitted requests that have not completed. The displayed KiB includes active, cached and pending detail reservations. Fallback meshes, shared source models, vegetation and GPU textures are outside that pool.

**Indirect light** switches between off, half-resolution screen-space GI with 4 rays and 8 steps, and full resolution with 8 rays, 16 steps and simulated bounce. The selection is saved in the scene and used in the main 3D view and player. Offscreen sources are not represented. Orthographic auxiliary panels keep their inexpensive preview path.

The **Partition quality** button selects a per-scene streaming profile shared by preview and cooked playback. Economy, balanced and high request 3 × 3, 5 × 5 and 7 × 7 neighborhoods before edge clipping. The next ring uses intermediate terrain with stride 2. The far stride is 8 for economy and 4 otherwise. All tiers retain boundary vertices. A page stays on its fallback until its detail is ready. Distant static proxies of the same type share a bounding proxy inside small spatial buckets. Approaching the cell restores individual static entities. The status strip counts saved proxy instances and high, middle and far tiles in that order.

Choose **World → Cells → Play cells** to build temporary cells from the current draft. This uses the same cook and streaming code as the desktop bundle. Move the spawn actor across the map to see live static entity counts, coarse proxies, detailed terrain tiles and pending requests. Stopping returns to the original editor document. Save and restore in this mode use a temporary checkpoint that expires at the end of the preview. Ordinary Play still supports editing the full live document.

Desktop bundles store an index in the map and content-addressed chunks in `content.xrgame/cells/objects/`. Keep the entire directory with the player. A chunk contains the static placements, their component data and the detailed terrain color samples for a 128-unit cell. Active cells use the original height samples and an eight-texel-per-cell surface map. Far tiles use decimated geometry with all boundary vertices preserved and two texels per terrain sample. The shared height field, terrain type grid and model assets still load at scene startup.

By default the player requests a 5 × 5 neighborhood and retains mounted neighbors for one extra ring to limit churn. Three Tokio workers can fetch static geometry and surface pages concurrently. Mounted actors receive ECS placements, local and global transforms and their reflected visual components. Unloaded cells keep inexpensive visual proxies. Re-entering a cell creates fresh ECS handles under the same authored IDs. A failed page displays an error and keeps the coarse representation. Editing and **--check** read and validate every chunk.

The automatic static set includes independent non-spinning roots with no components beyond Visual and Appearance. Spawn and goal points, parents and children, prefab members, targets of reflected entity links, material graphs, physics bodies, animation and game logic stay resident. The compiler keeps actors resident when it cannot inspect an extension. Static pages are immutable during playback.

## Workspace and recovery

The horizontal split has a scene tree, a fit-to-panel viewport and an inspector. Drag either divider to resize the panes. A project remembers the split in a local `.xrack-recovery.layout` file. Standalone maps keep a sibling layout file. The player uses its own viewport.

- Filter the scene tree by name or number. The tree retains matching ancestors. Drag a row onto a new parent to move the subtree in one undo step. Use the bottom scene tabs to switch documents without losing the selection. Use **Find** to reveal the current selection. Search the resource list and drag a resource into the scene. The inspector supports scrolling, filtering field paths or labels and picking an entity, asset or enum from a searchable list. A graph selection scopes the inspector to the node or edge.
- **Save** writes the current scene, new scene files, new imports and project settings. **Save all** (Ctrl/Cmd+Shift+S) also saves existing scenes with inactive edits. The count includes modified documents, catalog changes and pending imports. Save checks the original revisions before starting and again at each write. Individual file replacement is atomic. A late I/O failure can leave some files saved. Review the error before retrying.
- Closing with unsaved local work prompts for confirmation. While editing, a 15-second timer checkpoints map contents and catalog metadata to `.xrack-recovery` in the project directory or `<map>.recovery` beside a standalone file. **Restore draft** validates all saved baselines and applies drafts in memory. **Ignore draft** requests confirmation to discard the recovery file. Unpublished external model files are not copied to the checkpoint. Save imports before relying on recovery. Network sessions and play mode do not write editor recovery files.
- **Box** selects object origins inside a dragged rectangle. **Snap** snaps horizontal translation to source tile coordinates and yaw to 15-degree increments. Dragging a selected group moves its roots in one undo step, including each descendant once. The undo log stores only changed positions and prefab origins for horizontal moves. Structural and component edits still use full snapshots. In **View**, switch between perspective and orthographic cameras or align along the major axes. A small tilt keeps ground-plane picking invertible.
- **Nearby** expands the selected source cell and its eight neighbors into full viewport objects. Other occupied cells show count buttons to jump to a new neighborhood. The complete hierarchy stays available. This is editor visualization filtering over an in-memory map. Playing and exporting still use the whole map. The single-map limits remain 8,192 objects and 2 MiB.
- Use **ECS Diagnostics** while playing to inspect simulation and extraction history. Click a bar, **CPU Peak** or **Latest** to inspect the retained frame. Viewport statistics, event log and selected entity are live observations and may be newer than the pinned CPU sample. **Float monitor** opens a secondary diagnostics window while returning to the viewport.

### Prefab override review

Create a prefab from a subtree with **New prefab**. Select any member and open **Overrides** below the viewport to compare the whole instance against its template. The left column lists the members. Click one to focus it in the viewport. A filled diamond marks a modified member. Dimensions X and Z are offsets from the instance origin in source-map units.

- **Apply** promotes the selected offset, class, component or field. Other copies inherit that change only where they still use the previous default. Internal entity links resolve to the corresponding member of each copy.
- **Reset** restores just that change in this copy. A change to a component's presence or stored structure is grouped so it cannot leave half a list or a variant without its payload.
- **Apply all to template** and **Reset all** operate on the entire instance. One action creates one undo entry. Close and reopen the review after an external edit. Each object belongs to exactly one template instance.

To nest templates, link the innermost subtree first. Select an unlinked parent and choose **New prefab** again. The new definition records child template references and placement offsets. Placing the outer template creates new, independently linked child instances and restores parent edges. Promote or revert a child by selecting a member of that child. Only the child's shared defaults are inherited by new copies. Existing child overrides stay local. Capture requires complete child trees with their original internal structure. Parent templates can only reference earlier definitions. Entity references within a template are remapped to the corresponding copies. External references retain their explicit scene IDs.

### Arrange a selection

Use **Multi** in the outliner or box selection, then **Arrange**. The last selected object is the primary anchor. The panel previews all changed objects, including children. **Confirm** commits the entire preview as one undoable scene edit. A failed preview leaves the scene unchanged.

| Operation | Effect |
|---|---|
| Align X / Z | Share the primary root's X or Z coordinate. |
| Distribute X / Z | Keep the two outermost roots in place and space at least three roots evenly, rounded to map pixels. |
| ↶ / ↷ | Turn the layout a quarter turn around the primary root. Each subtree moves rigidly and keeps its authored orientation. |
| Grid snap / Spacing % | Snap each root to a positive pixel interval or scale offsets from the primary root by 1–1000 percent. |
| Local X / Z | Translate by the signed pixel distance along the primary object's yaw axes. |
| Parent to active / Make root | Reparent independent selected roots without changing their world coordinates. |

When a parent and its descendant are selected, the parent determines the translation for the whole subtree. A prefab origin follows when all of its members move by the same delta.

### Replace model references

In **Content browser**, select an imported mesh and open **References → Replace model references**. Click a source file to list the models built from that input, then choose one to return to its object references. For replacement, choose the current scene or the entire project and pick a different loaded model. The viewer compares the two meshes at normalized preview scales. Review the affected scenes and counts for point objects, template members and vegetation layers. Confirmation requires the same source, scope and unchanged affected drafts. All staged replacements are checked before the first document is updated. Each affected scene receives its own undo entry. Use **Save all** to persist the project. Model files stay in the asset catalog. Replacements preserve placement classes and tint, including when the original model was implicitly chosen by class.

## XRack visual logic

Use **Blueprint** in the top bar with one object selected. A new object shows the [actor.xr](../../crates/xrack-game-editor/src/logic/actor.xr) template. **Attach to object** attaches it unchanged. An edit or import also attaches it. Ordinary **Undo**, **Redo**, **Save** and project export include the source. **Remove logic** detaches it. Node positions are saved with the local workspace layout.

Select a statement card and use **Duplicate** to copy it immediately after the original, including nested branches. A duplicated local definition gets a fresh identifier. **Wrap in if** encloses a selected statement in an initially true condition with an empty alternative. Edit the condition through its expression input. The editor checks scope, types and affected shared instances before committing the source change. One undo reverses each operation.

During a debug session select **Pin sample** to retain one immutable execution sample. The inspector compares watched fields and local variables against that statement, including additions and removals. **Previous execution** and **Next execution** locate the selected node across recorded calls, including multiple executions within a call. These operations pause playback without restoring or modifying live ECS state. Choose **Unpin** to return to adjacent sample comparisons.

1. Run **Preview** with frame 24 and hp 45. The true branch emits a 48° yaw and 125% scale. Set hp to 50 and run again to reach the other branch. **Next** walks the recorded interpreter stops and local values from this invocation. The two preview inputs are independent of the live world.
2. Click a triangular output and choose a toolbar entry. A branch has three insertion points. **True** and **False** append inside that block, while **After** inserts after the complete conditional. Drag a triangle to another statement's execution input to move that statement (including its children). To insert first, use the tick output. Deleting a conditional also removes its two blocks.
3. Round outputs represent parameters and local variables. Drag one onto a round input to replace that entire expression. Both kinds of wire also accept two clicks. Select a node to edit its expressions, then use **Apply expressions**. Drag a card to move it, scroll to pan, and use the zoom buttons or **Arrange** to reset the view.
4. Use **Source .xr** to edit the same component, then **Check and apply**. The compiler checks each edit before it enters scene history. Repair a rejected text draft or use **Revert**. Apply before changing objects, saving the scene or playing. **Save as .xr** writes a new file from the text buffer and refuses to overwrite an existing path. Edit it in the XRack LSP and use **Import to object** to apply the file as one edit. One-time imports remain embedded when the project moves. Use a file link for continuous editing.
5. To try movement, select a root with no collider or other motion controller, insert **Move** after tick, then use **Play** and **Return to scene**. The two inputs are velocities on X and Z. Stop to return to the authored position.

The visual editor accepts an ActorLogic object with the sample tick signature. The pose, tilt and drive outputs are optional. Adding an output card declares the corresponding signal. [Portable scripted actors](../../docs/game-workflows.md#share-code-and-isolate-state) can use private properties, typed instance inputs and bounded loops. Studio retains the original source and uses read-only cards for scripts outside the visual editing subset.

The visual editor supports immutable and mutable local bindings, assignments, integer, float and Boolean literals, references, unary, binary and conditional expressions, nested result calls, conditions with optional `else if` chains and an optional `else` block, reflected field reads, registered host methods, event slots and host signal emissions. Limits are 32 KiB of source per object, 128 nodes including the entry, eight levels of statements and 256 distinct sources per scene. Expression complexity is checked separately. Imports, resource lookups, loops and general function bodies are outside this view. Use the regular XRack toolchain for other documents.

The graph preserves the spelling and comments in an `else if` chain.
Replacing a condition edits only that expression. Adding another statement
to the same false arm introduces braces to keep the new statement inside
that arm. [The sound actor](samples/sound.xr) is a runnable example.

A condition without an `else` branch exposes both outputs. Connecting the
first action to the false output adds the missing block. Edits to the
condition or true output preserve the original single-branch form.

The editor projects parser spans and token offsets onto cards. It stores only the XRack source in the reflected XRack component. The compiler and MLIR interpreter run the component, and Rust slots receive signals synchronously. Play and the bundled desktop player share an instance per distinct source within a session. Tests also compile the sample with Rust AOT. Saving a scene does not generate a native executable for its edited source.

| Host interface | Meaning |
| --- | --- |
| `tick(frame: int, hp: int)` | Called at frame zero and after each 20 ms simulation step. Objects without Vitals receive hp 100. |
| `pose(yaw: int, scale: int)` | Override displayed yaw in degrees and scale in percent, clamped to 25–300. |
| `tilt(pitch: int, roll: int)` | Override pitch and roll in degrees, clamped to ±180. |
| `drive(vx: int, vz: int)` | Request planar velocity for the next step, clamped to ±8 units per second on each axis. This simple controller yields to a manual destination or squad goal. |

For pose, tilt and drive, the last emission of each signal in the tick wins. With no emission, appearance falls back to the current component value and requested velocity returns to zero.

### Expressions inside script nodes

The [Flipbook example](samples/flipbook.xr) uses the same source in the visual graph,
interpreter and generated Rust. Attach `Appearance` and `Flipbook` to the actor.
`root.sprite-frame()` reads the current frame. `root.play-sprite(first, frames)`
starts a valid contiguous run at the actor's existing speed and mode.
`root.pause-sprite(paused)` freezes or resumes the current phase.
A one-shot emits `sprite-finished(frame)` once after the final frame's duration.

An input expression can contain math functions, a conditional, a reflected read
or a declared call returning a value. For example,
`Math.clamp(root.read-int("Appearance", "scale"), 25, 300)` reads a field
inside a computation. A skipped conditional arm or short-circuited operand
does not invoke the callback. Fields still require literal component and
field paths. Extracted pure functions cannot call a host or read actor state.

### Mutable locals and persistent timers

Select **let mut** to create a writable local, then select its statement and click **Set**. The new assignment initially retains the current value. Select its input to enter the desired expression. An assignment changes the value seen by subsequent reads, including reads after an if block. The declaration pin identifies the variable, and the execution wires determine when its value changes. [countdown.xr](samples/countdown.xr) runs in the interpreter and AOT tests.

Local values live for a single invocation. For a persistent timer, attach **ActorTimer** from the component catalog. Set remaining ticks and optionally a repeat interval. At 50 Hz, 100 ticks equal two seconds. Under **Methods** use `start-timer(ticks, repeat)`, `pause-timer(paused)`, `timer-left()` and `stop-timer()`. Subscribe to `timer-elapsed(count, total)` to react without polling. Sleeping actors can deliver multiple expirations in one callback. The saved component retains the remaining time and total count, even if other actors share the same source.

### Debugging a running blueprint

Open **Blueprint** on an attached actor, then click **Debug** to record its real invocations in Play. **Preview** still runs an isolated input example. With a clean source buffer, place the caret inside a statement in **Source .xr** and click **Go to node at cursor** or press Ctrl/Cmd+Enter. The editor uses UTF-8 source ranges and selects the innermost enclosing statement.

1. Click the line number on a card or select it and press F8 to toggle a breakpoint. Event entries, tick and individual statements can all be marked. The sidebar lists breakpoints before Play. **Clear** removes the current actor's breakpoints. Closing the debugger leaves armed breakpoints in effect.
2. Under **Component API → Field**, click ☆ next to up to three scalar fields. The strip above the graph shows their values at the end of the recorded frame. An invocation's argument values and the locals at each statement are shown separately. A watch added during Play begins with the next recorded frame.
3. Start **Play**. When the interpreter passes a marked node, the editor finishes the current fixed step, commits the ECS changes and pauses on the first hit. It selects the actor, reveals the card and opens its real call history, even when the graph was closed. Local variables correspond to the instant before the selected statement ran. No statement or method is re-executed to build the trace.
4. The timeline holds the latest 120 invocations per tracked actor. A single simulation frame can contain both tick and multiple signal deliveries. Blue bars represent ticks, green bars represent events, and red bars indicate calls that hit a breakpoint. Select a bar, use **Previous** or **Next**, or return to **Jump to latest**. Select a statement in the right panel to see its inputs, locals and the results of that invocation.
5. History navigation pauses Play without rewinding the world. **Previous** and **Next** move through recorded statements. The top-level **Step** advances the simulation by one frame. **Resume** resumes until the next breakpoint. Stop, restart, checkpoint restore or logic reload discard old execution history.

For the [event example](samples/events.xr), mark the call to `resize` in `second` and watch `Appearance.yaw` and `Appearance.scale`. At frame 50, `seconds` is 1 and the scale is 125%. Select the preceding tick to compare the two calls in that frame.

The workspace layout file stores positions, breakpoints and watch choices by scene and placement. Node keys use the entry, branch path, operation and occurrence among similar siblings. Whitespace, line changes and unrelated insertions preserve those keys. After rearranging multiple identical calls, check their markers. **Arrange** clears custom positions for this actor. Temporary spawn settings expire with the simulation. Debug history stays in memory. The exported desktop player runs the ordinary interpreter without editor tracing or pauses.

### Conditional breakpoints

During Play, **Over** and **Out** advance through the captured invocation at the same or shallower depth and at shallower depth respectively. The inspector shows the interpreter frames including their source locations when available. Nested statements use the caller card without incrementing that card's breakpoint counter again. Yellow wires identify the current execution and data inputs. Click a watched value to find the previous different value in the retained history. The world remains at the latest committed state.

For numeric conditions choose **Changed**, **Increased** or **Decreased** to compare against the previous finite value at this node. The first observation establishes a baseline. Missing values do not replace it. The every-N filter counts matches. A change to the rule resets its baseline.

Select a card in **Blueprint → Debug**, open **Condition**, and specify the source, comparison, integer threshold and match interval. **Apply and enable** also arms a previously unmarked node. For example, enter `tick`, choose ≥, enter 50 and set the interval to 2. When this statement executes on every tick, the first pause is after tick 51. Counters are per actor and node. They count matching visits, including repeated visits within one step.

- `tick` is the fixed-step index. A local such as `angle` is read from the interpreter snapshot immediately before the statement. On the declaration itself, the value may still be unavailable.
- For a component field, first star it in **Component API → Field**, then enter the displayed path such as `Appearance.yaw`. This compares the committed end-of-step value. Unavailable or nonnumeric values skip the match. A boolean compares as 1 or 0.
- The debugger never evaluates the source as an expression or invokes a callback again. Changing the filter resets its count. Unchanged counters survive a change of debug focus. Starting a new session resets counts. **Clear rule** restores an ordinary breakpoint. Removing a breakpoint removes its filter.

### Finding nodes and reusing expressions

Open **Blueprint → Component API → Node** or press Ctrl/Cmd+F in a graph. Search by entry, node title, field path, expression or line number (for example, `L8`). Click **Find** to reveal a result.

To extract a reusable calculation, select an ordinary `let` node, switch to **Function**, enter a unique name and choose **Extract**. The editor asks the XRack compiler for the inferred scalar types. It moves the initializer into a private pure function and replaces it with a call in one edit. **Invoke** inserts a call with editable inputs and an output pin. **Edit** shows the return expression. **Check and update all calls** recompiles the entire object and leaves the previous source intact on failure. A function may be deleted after removing its last call.

See [functions.xr](samples/functions.xr) for the extracted angle calculation. Functions are local to one source, with up to two integer, Boolean or float parameters. They contain one return expression. Side effects, external resources and further calls are outside this subset. Use **Source .xr** to edit the complete declaration.

### Reflected component fields

Select an object with **Appearance** attached, open **Blueprint** and attach the template. In **Component API → Field**, search for `yaw` or `Angle`. The palette displays each scalar's type, value, label and declared bounds. During Play it shows the live values. To reproduce the rotating example directly, import [field-actor.xr](samples/field-actor.xr) on that object. Its tick reads the current yaw, adds two degrees, wraps at 360 and writes the result back.

- Choose a triangular output before inserting a field node. **Load** adds a local binding with an output pin. **Write** starts with the current value. Replace the input with an expression or connect another node's round output.
- The editor inserts ordinary typed XRack declarations on first use. A read uses a callback such as `root.read-int("Appearance", "yaw")`. A write emits a signal such as `root.write-int.emit("Appearance", "yaw", next)`. The component and path must be string literals. Field reads appear as standalone `let` bindings so the graph has a source pin for each read.
- **Preview** reports reads and proposed writes in execution order without publishing them to the world. **Next** steps through the recorded graph statements. During **Play**, reads see earlier writes by that object in the same invocation. Field writes across objects are committed at the end of the tick only if all of them pass reflection checks. A failed batch pauses Play without rolling back the physics step. Stopping discards the live world. Reload and checkpoint restore do not apply a second field increment for the current frame.
- The `pose` and `tilt` signals override the displayed appearance for their tick. Remove those calls to see the underlying Appearance values directly. Writes target the current actor only.

Rust components registered through `studio::open_with` or `open_project_with` participate through the same `Registry` used by the inspector. Integer, float and Boolean leaves are supported, including nested properties and indexed array elements. The interface checks the field path and scalar kind against the target actor, and the registry enforces numeric ranges and read-only metadata. Skipped fields are absent. Native controllers, graph structure and other fields that need rebuilding are protected against runtime writes. Custom component types must also be registered by the host running the scene.

### Reusing a blueprint

Choose an object with an XRack component, open **Blueprint → Blueprint library**, give the component a name, then click **Publish shared component**. On a second object choose **Attach** or **Replace with component**. The library shows the number of instances. **Make independent** keeps a local copy of the current source. Each operation is a single scene history entry.

Graph and text edits to a shared component are compiled with the existing XRack toolchain. Every affected instance must provide the required fields, typed callbacks and event targets. An incompatible instance prevents the entire edit. The scene stores the group name and ordinary `.xr` source on each instance so copies and exported projects remain self-contained. Play rejects inconsistent copies of a shared component. Removing or unlinking the last instance removes the name from this scene's library. Use **Save as .xr** and **Import to object** to transfer the logic between scenes.

### Project blueprint assets

Choose **Blueprint → Project blueprints** in a local project. The catalog in `blueprints.json` stores ordinary XRack sources and parent references with typed defaults. It travels with project export, desktop bundles and cooked releases. Standalone maps can play a materialized instance without a catalog.

1. Add a top-level scalar literal to the tick function of an independent blueprint, for example `let speed = 2;`, and use it in an expression. Apply the source and choose **Publish source**.
2. Choose a parameter in the catalog. Change its value, give the new asset a name and click **Create variant**. Integers, floats and booleans retain their type. Computed expressions and event-local values stay private.
3. Open another scene, choose the asset and click **Replace logic and attach**. Use **Apply override** to change only this instance. **Reset parameter** returns to its inherited default. With no parameter selected, reset clears every override.
4. To edit the graph or text of a linked instance, first use **Make local**. To publish a revision, select the base asset and confirm **Update from source**. The editor checks the hierarchy and affected scene objects before replacing the catalog. **Pull updates** updates an instance while retaining its overrides.

Publishing, deriving and revising are immediate project-file operations. The catalog rejects stale concurrent saves. Instance edits belong to scene history and require a scene save. The catalog supports 128 assets, 16 inheritance levels and a 2 MiB file limit. The scene stores a resolved source snapshot, so an asset revision never silently changes existing gameplay.

### Linked actor reads

**Blueprint → Component API → Links** lists scalar fields one reflected EntityRef away. For example, [linked.xr](samples/linked.xr) follows Skill.target and reads Appearance.yaw. The component names and field paths are static string literals. Retargeting the entity reference changes the observed object without a source edit. Preview resolves against the draft or the current session. Play resolves a live handle through the object layer and reads the target before that frame's blueprint writes commit. This prevents object iteration order from changing the result. Missing or incompatible targets produce an error. Direct linked field writes remain disabled. Use a registered method to change another object.

### Reflected Rust methods and events

Open **Blueprint → Component API** on an object with an attached XRack component. Switch between **Field**, **Method** and **Event**. The lists include registered interfaces on the object and on objects referenced by a top-level EntityRef. Search by owner, reference path, name or signature.

The [routed example](samples/routed.xr) calls `via-skill-target-turn-by` on the object referenced by `Skill.target` and receives its `via-skill-target-ready` event. The palette generates ordinary XRack callbacks and signals. The alias format is `via-<component>-<field>-<registered name>`. Components use their unique lowercase spelling. Use simple component and field identifiers without hyphens. Exact registry names take priority over aliases. A target needs the registered component and can receive calls and publish events without its own XRack logic.

Each fixed step resolves the references to live entity handles. The host executes actors by stable placement ID. Each actor runs tick followed by its subscribed events. Multiple calls and local field writes to the same component share one draft for the frame. Failed invocations discard the pending changes. Linked field reads still use the frame-start snapshot. Use a return value if a caller needs the immediate result. The generated Rust host for the example can bind `on_via_skill_target_turn_by` and emit `emit_via_skill_target_ready` directly.

- Choose an execution output, then click **＋ Invoke** on a method. Returning calls produce a local variable with an output pin. Void calls only affect execution. An ordinary XRack callback declaration connects each method to Rust.
- Click **＋ Subscribe** to insert an independent event entry. Each entry consists of a signal declaration and a local `on root` slot after `tick`. Add statements using its triangular pin. The round pins expose the payload. Variables belong to that entry only. **Find** selects an existing entry. **Unsubscribe** removes the declaration and its block as one undoable edit.
- Select a node in an entry and run **Preview**. The editor invokes only that entry with the values entered in the inspector. It shows the interpreter trace and method return values. The receiver is a detached component copy. Play invokes tick, then dispatches matching ECS events through the root signals. Methods and field writes on the same component see the same pending state. A failed invocation discards the component changes for that frame. Physics that has already advanced stays at the new frame.

The [events example](samples/events.xr) calls `turn-by` every fixed step and subscribes to `second` to change scale. The generated Rust host can send the same event with `actor.emit_second(2)`. The interpreter uses `instance.emit_signal("second", &[Value::Int(2)])`. Both reach the XRack slot.

| Owner | Methods | Events |
|---|---|---|
| Appearance | turn-by, resize, orient, reset-pose | ready, second |
| Attributes | | damaged, defeated |
| Skill | | cast-started, cast-interrupted, cast |
| Brain | | rule-changed |
| Blackboard | remember-flag | |
| Inventory | item-count, equip-item | loot-received |
| CharacterMotor | read-velocity, set-velocity | |
| Flipbook | play-sprite, pause-sprite, sprite-frame, play-clip, active-clip, has-clip | sprite-frame-changed, sprite-finished, clip-finished, clip-looped |
| InputActions | has-action, action-held, action-pressed, action-released, input-movement, input-look | action-changed |
| ActorTimer | start-timer, pause-timer, stop-timer, timer-left | timer-elapsed |
| SoundSource | play-sound, stop-sound, pause-sound, sound-frame | sound-finished |
| QuestLog | | quest-advanced |
| Feedback | | play-cue |

The **ready** event carries the placement ID at world start or on the first step after spawning. **second** carries elapsed whole simulation seconds. Restoring a checkpoint or reloading logic does not replay old events. Events match full ECS handles, including generation. The registry observes current-step events without consuming them. Event types dispatch in name order and messages within one event type follow the producer's order.

The [motor example](samples/motor.xr) reads and writes a reflected three-dimensional velocity. Add a CharacterMotor to a root actor with no Body, then use this source as its XRack component. The Studio test runs the same source through AOT callbacks, the live actor and a checkpoint restore.

#### Registering a plugin interface

After registering the component, expose methods and map ECS payloads to a target entity. Names are unique within a registry. Use XRack-compatible identifiers. Actor methods and queries support up to four parameters and a single result or `()`. Actor signals support up to two parameters. The [action chain](samples/action-chain.xr) uses four named directions and queues sprite clips. Use `i64`, `f64`, `bool`, `String` or `[f64; 3]`. Vectors use the existing `vector3d` DSL type. In a preview value box enter three finite coordinates separated by commas. In source use `Vector3D.new(2.0, 0.0, -1.0)`.

```rust
registry.register_query::<Meter, (), i64>(
    "Meter", "read-level", &[], |meter, ()| Ok(meter.level.into()),
)?;
registry.register_method::<Meter, (i64,), i64>(
    "Meter", "raise-by", &["amount"],
    |meter, (amount,)| {
        meter.level = meter.level.checked_add(amount)
            .ok_or(xrack_ecs::EditError::InvalidValue)?;
        Ok(meter.level)
    },
)?;
registry.register_event::<Meter, LevelChanged, (i64,)>(
    "Meter", "level-changed", &["level"],
    |event| Some((event.entity, (event.level,))),
)?;
```

The event mapping runs against typed events published with `world.send(...)` by a Rust system during the simulation step. Return `None` to filter a payload. Registering a method explicitly authorizes its Rust implementation to modify the receiver. Keep the implementation confined to the supplied copy. External I/O, shared mutable handles and other side effects cannot be undone by preview or rollback. The same plugin registrations are needed when opening and running the project.

## Node tools

In a material graph, **More** adds **Fresnel**, **Invert**, **ORM Channel** and **Emission color**. Feed a texture or a color expression into an ORM node and connect it to the surface. Red sets per-fragment indirect visibility. It multiplies the existing material occlusion before ambient lighting, debug visualization and surface capture. It leaves base color, direct lights and emission intact. Green drives roughness and blue drives metallic. An emission input overrides the simple glow value. The surface accepts one input per semantic channel in any order. The generated shader is checked before committing the edit. The WGSL panel lists source lines, unused nodes and default inputs. Click a diagnostic to select its node.

The behavior, animation and material editors share a scrollable 4096 × 4096 canvas. Zoom from 25% to 200%, click the percentage to return home, click an output number to select an edge, or use **Arrange** for a breadth-first layout. Ctrl/Cmd+D duplicates the selected node without its edges. Node creation and wire changes remain subject to the graph limits below.

### Debugging a motion graph

With a character selected, open **Animation → Graph** and enable the graph. Select a state, click **Break on entry** and start Play. The animator records the requested pose, actual guard, source and destination nodes, dwell ticks and transition duration. The editor pauses after the fixed step that entered a marked state. The highlighted transition and live blend indicator use the running animator. During a cinematic clip section, the graph still reports the underlying game animation.

Use **Previous transition** and **Next transition** to browse the last 256 state entries retained across the session. **Follow live** selects the newest entry for this object. Reviewing history leaves the simulation at its current tick. Breakpoints are local to the editor session and are scoped by scene, object and state ID.

### Editing and testing transitions

On an attached animation graph, select a state. The bottom buttons cycle the state pose, imported model clip and repeat flag. A pose change also restores the corresponding Animator clip and loop default. Use **Transition** to select an outgoing edge, change its priority, choose a matching or explicit input guard, or use the **Hold frames** field and **By frame** to set a dwell threshold. The blend controls adjust the selected edge by one tick. Each accepted edit uses the document history.

Choose a test input and elapsed ticks (0–60000), then click **Simulate**. The result identifies the destination and number of lower-priority matching edges. The probe reads the same ordered guard iterator as `Graph::transition`. It tests one transition from the selected state and leaves the player, timeline and document unchanged. Re-run after changing test inputs. During Play the debugger displays actual transition events.

### GPU material graphs

1. Select an object and open **AI → Material** or **Material → Edit material** from a tab group. **Checker example** builds a connected four-node example on an object without a material graph. **Enable graph** starts with a Mix node.
2. Choose **＋ Color**, **＋ Blend** or **More nodes**. Drag a node’s right port onto the node supplying one of its inputs. You can also click the port and then the supplying node. Links point from output toward dependencies. The first link supplies A, the second B. Select a link and use **Move to front** to change the order. **Set output** chooses the root.
3. Select a node to edit its values in the details panel. Drag a slider and release to commit one undo step. Click a color chip for the color picker. **Copy** and **Paste** in the material header copy the entire graph between objects or scenes in the current workspace. Pasting creates an independent, undoable copy.
4. Drag across the preview to rotate the sphere or cube. **WGSL** shows the generated surface function. The preview, scene and exported player use GPU material snapshots built from the graph. The project stores the typed graph. It never loads arbitrary WGSL from a map.

For a connected or unused node, choose **Solo node** to display just that expression and its WGSL in the graph editor. The level and exported object keep the original output. A normal map is previewed on a temporary surface. **Swap A / B** changes both input slots in one operation. **Remove unused nodes** removes the nodes unreachable from the authored root. The editor validates child instances before committing, so a referenced override prevents removal. Undo restores the complete operation.

| Node | Inputs | Behavior |
|---|---|---|
| Color | 0 | RGB, each channel 0–255 |
| Mix | 2 | Weight 0 chooses A, 255 chooses B |
| Multiply / Add | 2 | Component-wise multiplication or clamped addition |
| Checker / Stripes | 2 | Density 1–255, alternating A and B using UV0 |
| Texture sample | 0 | PNG color with independent U/V tiling and quarter turns |
| Normal map | 0 | Tangent-space normal and strength |
| Surface output | 2 | One color input, an optional normal map, roughness, metalness and emission |

Missing inputs use the authored Visual tint, defaulting to white. Meshes with degenerate UVs use a world-space projection, so patterns on those surfaces can shift as the object moves. The output overrides the object’s surface. The override applies to the object as a whole. Imported submesh slots are not individually editable here. The graph rejects cycles, duplicate links, incompatible outputs and excess inputs. Only reachable nodes contribute code, with one temporary per shared expression.

### Reusable material expressions

Select a color-producing node and click **Function**. Name the expression and save the selected subgraph. A library entry contains the reachable typed nodes, wires and defaults. The first two constant colors in node ID order become optional inputs A and B. Cycle these inputs to select compatible caller nodes or retain their defaults.

**Insert node** expands a new independent expression with fresh IDs. **Wrap selected nodes** connects the current expression as input A and redirects its old consumers to the expanded output. The operation checks link types, capacity, cycles, GPU shader generation and existing instance overrides before committing one history entry. Undo restores the original connections. Already expanded expressions are independent of later library changes. The exported map contains ordinary material graphs. Projects include a separate versioned function library.

### Versioned material calls

**Reference** and **Reference and wrap** retain a versioned link alongside the baked graph. Edit the original expression and choose **Publish** with the same function name. The editor checks every affected scene, including open background scenes, before replacing any graph. It preserves caller-supplied inputs, stable node IDs and layout. Existing local node or wire edits prevent overwrite. A changed output, parameter set or node identity requires detaching and relinking.

Use the history arrows to choose an earlier version and inspect the number of changed fields. **Roll back** publishes the selected body as a new version. **Sync all** updates retained older calls after undo. **Detach** on a generated node leaves an ordinary editable expression. Save all affected scenes after a publication.

Project libraries are stored in `materials.json`. Private layouts do not populate the project library. Versioned definitions are included in project exports and cooked installations. Standalone maps keep a local library. **Export** writes one selected definition with all historical versions to a new JSON file. **Import** checks the entire file before adding anything, including graph types, generated surface programs, texture keys and naming conflicts. Import matching texture assets first. A second editor holding an outdated library must reopen before publishing.

### Textured surfaces and linked instances

Select a second object and open **Instance** from the bottom bar or **Material → Instance editor** in the workbench. Choose an object with a surface graph. The inspector shows the inherited and current values. **◆** marks local changes. Drag a slider or cycle through imported images to preview the result. **View parent** temporarily hides the overrides. **Reset** and **Inherit all** clear individual or all overrides. **Apply instance** commits the draft as a single undo step.

In addition to the surface properties, the instance can override RGB channels, pattern density, blend weight, texture image, tiling, quarter turns and normal strength. Overrides identify the node and parameter. Changes to other channels on the parent remain live. Resolution rejects duplicate channels, missing nodes, incompatible types and invalid values.

- Use **Import PNG Texture** in the material details panel for color and normal images. The existing model import path keeps its grayscale PNG heightfield behavior. A batch is decoded before it is applied. Save the project to retain copies in the asset manifest. A logical key ending in `.xrtex` distinguishes an image from a model.
- On an object without a graph, **Textured material** connects a color texture to a new surface and looks for a normal texture with `normal` or a trailing `_n` in the filename. Use **More nodes** to add a texture or normal map manually. Click the filename in the details panel to cycle through the available images. The color graph accepts up to four distinct reachable images. U and V repeat from 1 to 32 times. The normal map uses the first color sampler’s UV transform. Tangent-space details require usable mesh UVs and tangents.
- Copy a graph whose root is a surface output. Select a different object in the same scene without a material graph. Open **AI → Material** and choose **Create instance**. Only the parent object ID and local overrides are stored. Roughness, metalness and emission inherit the parent value until overridden. The raw inspector displays inherited values as -1. Use **Inherit** to clear overrides or **Make independent** to bake the current result into a separate graph. **Paste** still creates a separate copy.
- A parent must own a graph directly. Instances do not chain. A parent in use cannot be deleted or lose its surface output while the link exists.

## Host extensions

Use [EditorPlugin](../../crates/xrack-game-editor/src/desktop/plugins/mod.rs) and `studio::open_project_with_plugins` to supply a set of trusted Rust extensions. The host can register reflected components, describe a tool panel, convert a dropped source into an importable file and modify a candidate map. The editor validates the result before recording a single undo step. Keep external side effects out of the map-edit callback. A stock player does not load arbitrary Rust extensions. Use a player with the same registry for custom components.

The built-in **Files → Extensions → Align to object center** tool aligns selected root objects along X. The first selected key in the ordered selection supplies the coordinate. Extensions run only in local edit mode. Projects cannot load native code by filename.

### Extending the command panel

The Rust SDK exports `ExtensionPackage`, `ExtensionRequirement`, `Contribution` and `EXTENSION_API`. Use `editor --extension-sdk` for the JSON catalog of built-in tool parameters. Run `editor --project Level.xrgame --check-extension path/to/package.json` to validate a candidate against this project's selected versions without installing it.

The optional `api` field defaults to 1 for legacy manifests. Each entry in `requires` names a package with an inclusive `min` and exclusive `before` version triple. The host validates the prospective enabled graph before persisting changes. Try [kit-traversal.json](samples/kit-traversal.json) after installing kit-2. While it is enabled, downgrading its prerequisite to kit-1 is blocked. Missing prerequisites, incompatible versions, self-references and cycles leave the previous installation unchanged.

Open **Extensions → Manage → Inspect package** to review a local JSON manifest. Try [kit-1.json](samples/kit-1.json) and then [kit-2.json](samples/kit-2.json). A manifest declares format 1, an ID, a title, a three-integer version and at most 24 entries. A tool entry names a statically registered host and command and supplies checked integer parameters. A blueprint entry supplies ordinary XRack ActorLogic source validated by the project compiler. Installation checks the manifest and stages its contents until confirmation. Loading a preset opens the command parameters. Loading a template opens an editable source draft. Neither automatically edits a scene.

Updates must increase the version. Up to four prior versions are retained. Disabling or uninstalling a package leaves previously committed scene edits alone. Packages use the workspace preferences and stay out of the player. The maximum manifest size is 48 KiB and the shared preferences limit is 256 KiB. These packages cannot introduce executable native libraries, custom instructions or a second script runtime.

`EditorPlugin::commands` returns stable command keys, titles and optional bounded integer inputs. Implement `run` to dispatch them. Existing single-action plugins continue to use `apply`. The editor rejects duplicate command keys and inconsistent ranges on registration. **Preview** executes the command against a private copy. **Run tool** revalidates and commits the staged copy in one history entry without repeating the command. Direct execution without a preview is supported. **Cancel preview** discards the candidate.

The `validate` hook checks draft edits, saves, Play and project export. `on_event` provides read-only access to the current map and selection for project open, scene and selection changes, tool commits, undo, redo, saves, and Play transitions. See the built-in alignment and X/Z offset commands in [plugins/mod.rs](../../crates/xrack-game-editor/src/desktop/plugins/mod.rs). Keep preview code free of external side effects. A scene transaction can undo map edits only. Hosts register trusted Rust plugins at startup. No native library is loaded from a project file.

### Named parameters and local presets

Use **Files → Extensions** to search across registered plugins by title, tool ID or command key. Select **Planar offset · X / Z** to try the built-in two-parameter command. Choose a parameter row to adjust its value. **Save preset** stores one local set per plugin ID and command. **Load preset** validates every field against the current schema. **Defaults** restores the declared defaults. Parameter changes invalidate a staged preview. Apply after preview to commit the already validated candidate in one undo step.

For a trusted Rust extension, implement `EditorPlugin::id` with a stable ID, leave `PluginCommand::input` empty, and return up to sixteen named `PluginParameter` values from `parameters`. Each parameter has a unique key and a bounded `PluginInput`. Implement `run_with` to consume the checked `BTreeMap<String, i32>` and edit the candidate. The single-input `run` API remains available. The editor rejects mixed schemas, duplicate identifiers and invalid defaults at registration. See the [built-in Align implementation](../../crates/xrack-game-editor/src/desktop/plugins/mod.rs) for both styles.

### Contributing native tool panels

Open **Tools → Extensions**. The built-in selection panel follows the main scene and links to the alignment and offset commands. Switch to **Scene composition** for component coverage and foliage counts.

A trusted Rust plugin implements `EditorPlugin::panels` to return up to 32 `PluginPanel` descriptors. Each key must be unique within that plugin. Implement `panel_items` to project the current read-only `WorldMap` and selected IDs into `PanelItem::Heading`, `Value`, `Meter` and `Command` rows. The host displays up to 256 rows per panel. Meters clamp to their visual range and invalid values are displayed as unavailable. The editor verifies command ownership against the active panel. Buttons open the existing command configuration and preview workflow. The UI is rendered by [studio.xr](../../crates/xrack-game-editor/ui/studio.xr). See the [built-in Align panels](../../crates/xrack-game-editor/src/desktop/plugins/mod.rs) for a working implementation.

## Asset reservations

In an authenticated shared project with uploads enabled, use the project panel to reserve the selected model file for 60 seconds, renew it or release it. Reservations belong to the connection, expire on the server and are released on disconnect. Other connections can still read the asset but cannot publish that file during the reservation. Sidecar files need their own reservations. Rust clients call `Collaborator::reserve_asset`, drive `sync` and consume `take_asset_result`. Existing generation checks remain in force.


## In-editor network play

Open **Tools → Multiplayer preview** and start one host with one to three clients. Each instance starts a separate game session from a snapshot of the active map. The lab starts paused. Step once or run on the 20 ms timer. Select an endpoint, issue a movement or skill request and inspect runtime ECS values and actor positions. Stop or close the window to dispose the sessions and sockets. No simulation edits are saved into the scene.

Connected UDP sockets use loopback only. **Possess selected** assigns an independent root actor to that endpoint. Select the same actor again to restore default control. Use an actor with motion or skill components suitable for the requested action. The host processes one command per step in round-robin order. Uplink delay and loss apply to client commands. Retried commands carry a sequence number to suppress duplicate execution. Downlink delay, jitter and loss apply to input history packets.

The bar chart records the worst connected client lag over the last 96 steps. Reordered and late packets recover missing steps from a 64-step input history. Use **Disconnect** to freeze one client while the other worlds continue. **Reconnect** restores a fresh world from the host's in-process checkpoint and opens new local sockets. Excessive lag also triggers checkpoint recovery. This is an in-editor local recovery path. The lab does not deploy a public server.

**Export CSV** writes a unique `xrack-network-*.csv` beside the scene. The most recent 4096 client samples contain step indices, link settings and cumulative per-client packet, byte, retry and snapshot counters. Position error compares one tracked actor at the same authoritative step. A disconnected sample has no position error. Samples are recorded when the host advances. A packet received later while paused can update the live display after its sample was recorded.

## Render diagnostics

During play, open **Diagnostics → Profiler**. The separate window retains up to 120 samples per stream. Click a bar to inspect a fixed step, use **Slow frames** to select the largest simulation plus extraction time and **Latest** to resume following. The 30, 60 and 120 buttons set the comparison budget only. **Freeze** leaves the game running.

**Export CSV** also writes `summary.json` with separate simulation, GPU and presentation data. It records percentiles, longest consecutive misses, the worst frame and its immediate neighbors. An unavailable clock is null. The export creates a new `xrack-profile-*` directory beside the scene. Join `frames.csv` and `systems.csv` on the fixed-step frame number. `viewport.csv` uses renderer frame IDs. GPU timestamp results and presentation intervals arrive independently. The window excludes unavailable and truncated timings from percentiles and counts repeated presentation IDs once. Empty timing cells denote missing data. A headless run may have GPU times without any presentation data.

Play and single-step use the [shared native runtime](../../docs/open-world.md#unified-native-game-runtime). In 3D play mode, **ECS Diagnostics** shows simulation and extraction time, network traffic and the last viewport frame with GPU timing, draw count and mesh and texture cache sizes. The viewport is sampled every 30 simulation ticks. GPU time is asynchronous and may be unavailable. A paused session can retain its last valid viewport sample.

Choose **ECS Diagnostics → Render submission graph**. Click a stage to inspect its direct inputs and outputs. The graph uses the renderer's dependency declarations. The labels count command buffers submitted on the current thread since startup. These counters include other viewports on that thread and do not measure time. Return to ECS for system timings.

For an asset conflict, use [the optional three-way block merge](../../docs/live-sessions.md#resolve-independently-edited-blocks) with the original base and your draft.

## Edit gameplay data

Open Arena and select **Game data** beside **Workbench**. Choose **Attributes**
to see health, mana, power, armor and regeneration side by side. Select a cell,
enter a value, and choose **Apply**. Click a column heading to sort. The input
keeps its canonical string, including full-width integers. Use `true` and
`false` for toggles.

**Fill** updates the selected field on all matching actors in this scene,
including matches on other pages. Check the count on the button first.
The table skips actors without that field. Invalid values leave the scene
and redo history unchanged. Use **Undo** to reverse a complete fill. **Save all**
persists the result. Use [the JSON sheet](../../docs/game-readiness.md#review-and-apply-balance-data)
to review changes across multiple scenes.

**Test cast** starts a separate simulation using the selected actor's skill
and target. It runs until the first tick with a matching effect, a rejection,
or 150 ticks. It displays the effect count, damage, absorbed damage, target
health, declared mana cost and remaining cooldown. It leaves the edited
scene and the player's saves unchanged.

### Configure local controls

1. Open Arena. Select a cell belonging to the player in **Game data**, then
   choose **Input actions**. Use the arrows beside the actor name and ID
   to select another actor, including one without any numeric fields.
2. Choose **Test inputs**. Press W and D together or tilt the left stick.
   The highlighted actions and direction display use an isolated copy of
   the bindings. Escape ends the preview. No simulation or save is modified.
3. Use **Attach input actions** to save the preset on the actor. Select a row
   and click a key slot. Press a key to assign it, Backspace to clear it or
   Escape to cancel. Choose a gamepad button from the list or press **Detect
   button** and use one physical button. Conflicts are rejected by default.
   Enable **Swap conflicting controls** to exchange two assignments.
4. Enter a new action name and choose **Add**. The script uses the exact
   action name. Update script references when renaming. The table, undo,
   redo and **Save all** share the scene history.
5. For a simple walking actor, choose **Enable top-down movement** and set
   the speed and radius in centimeters. Close the table and play. WASD, the
   arrow keys, the D-pad and the left stick can steer the actor. Releasing
   input stops it. A ground click starts a route until the next manual input.

For a physics character, attach `InputActions`, `Appearance`, `CharacterMotor`
and [actions.xr](samples/actions.xr) on an independent actor without a
top-down controller. The script reads the move vector and turns on an
`interact` press. The [actor API](../../docs/game-development.md#named-actor-actions)
describes action timing, device routing and save behavior.

The portable player selects the first spawn with bindings, falling back
to the first local input actor. It offers a virtual stick for directional
movement. The touch button follows the character's named jump action,
then `interact`, then a non-directional action on the south button.
The controls hide while paused or during dialogue. Existing ground taps
remain available outside them.

### Edit collision shapes

1. Select the actor and open **Game data → Collisions**. Use **2D** or
   **3D** in the header to change dimension. The layer settings are shared.
2. Select **Solid**, **Area** or **Probe**, then **Add**. A solid blocks
   movement. An area receives enter, exit and crossing events. A probe
   reports the nearest matching object. An actor can own all three.
3. In 2D, drag in the local grid to move the shape or aim the probe. Each
   completed drag is one undo step. In 3D, use the arrows to orbit and
   **Edit local rotation** to adjust angles. The preview shows full
   dimensions in centimetres and uses the same geometry as the viewport.
4. In **Layers and masks**, add a filter and click layer numbers to toggle
   membership and detection independently. The first bit is layer 1.
5. Return to the viewport and enable **Collision**. Walk into the area.
   The color changes while occupied. Check the probe's contact point
   and surface normal. Disable the debug view before taking a clean shot.

The probe tab has an **Ignore parent** toggle and an explicit exclusion
list. Use the arrows to select another object, or enter its ID or unique
name and choose **Find object**. Then click **Exclude** to ignore it.
**Include again** reverses that choice. **Clear list** leaves
the parent setting intact. Both 2D and 3D apply exclusions to thin rays
and probes with a radius. Undo and redo apply to each edit. Try
[scan.xr](samples/scan.xr) for the runtime equivalent.

For a working gate, give an actor `Appearance`, `Area2D`, `Collider2D`
and `RayCast2D`. Make its sensor larger than the door and attach
[gate.xr](samples/gate.xr). For a 3D detector, use `Appearance`,
`Area3D`, `RayCast3D` and [sensors.xr](samples/sensors.xr).
See [collisions and sensors](../../docs/game-development.md#collisions-and-sensors)
for units, signal names and the difference between movement and query masks.

### Tune a 3D character

On a root actor without another controller, open **Game data → Character
movement** and select **3D**. Choose **Enable local controls** to add a
capsule and action bindings. The chart measures a held jump and a short
tap on a flat floor at 50 Hz. Slopes and actual obstacles in the scene
can alter the result. Change **Jump**, **Retained speed** and gravity,
then check the peak height and landing time. Use **Capsule** for steps,
support, floor snap and collision reports. Use **Air and walls** to allow
a second jump or configure wall sliding and pushes.

Choose **Add motor only** to drive motion from Rust or an actor script.
[character.xr](samples/character.xr) expects `CharacterMotor`,
`Appearance` and `InputActions`. It distinguishes a key press from its
release and reacts to an actual landing.

### Build a platform level

1. In **2D layout → Tiles**, select ground and choose **Platforms**.
   The green button above the map cycles through Auto, Empty, Solid,
   One-way, two slope directions and Ladder. Use the existing stroke,
   rectangle and flood tools. Auto removes an override. These edits
   leave the art layers and top-down passability unchanged.
2. Paint a solid floor below a spawn, a one-way ledge within jumping
   distance and a vertical ladder. Place the character centre clear of
   solid tiles. A level without a tileset or art layers can display the
   collision tiles directly while prototyping.
3. Open **Game data → Character movement** on the spawn. Switch to **2D**
   and enable local controls. Set the body size, jump and climbing speed.
   Try the [platform actor script](samples/platform.xr) with `Appearance`.
4. Select another actor, switch to 2D and choose **Add moving platform**.
   Set its width and top offset, then add a patrol to move it. The actor
   position is the horizontal centre of the upper edge. Riders can inherit
   the platform velocity at takeoff.
5. Play. Use left and right to move, up and down to climb and Space to
   jump with the default bindings. Press down and jump together to drop
   through a one-way ledge. A ground click tests a sequence of walks,
   climbs, drops and jumps. Manual input cancels the remaining sequence.
   Check the [platform search limits](../../docs/game-development.md#platform-movement)
   when a target cannot be reached.

### Record a local Play session

1. Save your project with an actor that has input actions. Press **Play**.
   The footer shows **Record from start**. This restarts the simulation.
2. Move with the keyboard or gamepad. Point orders, casts and dialogue
   choices accepted before a completed step are included. Pause and step
   through the simulation as needed.
3. Choose **Finish recording**, then **Save replay** to a new `.xrreplay`
   file. The editor keeps the most recent recording in memory. Save it
   before leaving the project or recording a replacement.
4. Click **Replay** or **Open replay**. A replay starts the matching scene
   from its initial state. Choose **Take control** to continue interactively
   from the current step. Finishing the replay pauses the simulation.
5. Drag the timeline under the viewport or enter a step number. **−1**
   and **+1** move one step. **Prev input** and **Next input** jump between
   input changes and accepted commands, including changes too close together
   to draw separately. The strip shows the selected player's action names.
   A plus marks a press and a minus marks a release.
6. A seek checks the replay from the start in small batches, retaining
   the current world until the new step is ready. **Cancel seek** or a
   replay error leaves the previous world paused. Script breakpoints can
   stop a seek before its target. **Record here** keeps the verified prefix
   and records new control input. Finish and save the branch under a new name.

~~~sh
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
"$editor" --project "$PROJECT" --verify-replay "$REPLAY"
"$editor" snapshot --project "$PROJECT" --view replay --replay "$REPLAY" --ticks 50 --output step-50.png
~~~

The verifier and snapshot commands select the recorded level by name.
An explicit zero-based `--scene` index must match it. Use `--view play`
for the player viewport or `--view replay` for Studio's controls as well.
Use a step at or before the end of the recording. See
[export a replay with synchronized audio](../../docs/game-readiness.md#export-a-replay-with-synchronized-audio)
for numbered GPU frames and a matching WAV.

Local version 3 recordings store action names, compressed input samples and resolved commands. They omit raw key names, device identifiers and saved games. The limits are 50 Hz, 36,000 steps, 36,000 accepted commands, an aggregate run budget and 8 MiB per file. The default verifier samples both player and non-player state. See [comparison modes and the command line](../../docs/game-readiness.md#record-a-local-input-trial) for the input-only and full checkpoint options. Record old local trials again. Version 1 network and checkpoint recordings remain separate.

### Edit dialogue and branching choices

1. Select **Game data → Dialogue**. Arrow buttons change the speaker. A track
   belongs to one actor's reflected `Sequence` component.
2. Choose **＋ Choice**. Enter a prompt and two distinct labels, then **Apply**.
   This inserts a choice and two editable outcome lines. Select each result,
   enter the response and choose a duration in ticks. A duration of 100 is two seconds.
3. Destination numbers start at one. The exit follows the final beat.
   Both choice destinations must point forward to different steps. A zero
   next step on a normal line falls through. A failed fact condition waits
   when the alternative is zero. **＋ Award** changes a named fact.
4. Use **Preview choices** to follow either outcome with private facts.
   **End preview** returns to the saved beats in the draft. Unreachable
   rows are marked. An edit that would collapse two choice destinations
   is rejected. A reflected sequence supports up to 64 beats.
5. Close the data panel, save and play. Blocking choices take precedence
   over timed lines. The desktop and touch players select simultaneous prompts
   by stable actor ID. Delayed input for an earlier beat cannot choose a second outcome.

## Create and play a project

The [desktop example](projects.rs) registers the Patrol and Arena starters
from [samples](samples/) with its game profile. Empty projects work in any
host. The launcher combines the [shared starters](../../templates/) with
host registrations, which take priority for matching IDs. Hosts can supply their own scene files and dependency manifests through
`GameProfile::with_project_templates`.

Build the desktop host and choose a new directory. The `arena` template starts in the skill trial and includes a second patrol level. Use `patrol` for the original example or `empty` for a single spawn point.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
"$editor" --new "$HOME/Prism.xrgame" --template arena
"$editor" --project "$HOME/Prism.xrgame"
"$editor" --project "$HOME/Prism.xrgame" --check 600
"$editor" --project "$HOME/Prism.xrgame" --export "$HOME/Prism-desktop" --bundle
```

`--check` simulates the requested number of ticks in **each** scene, without opening a window. The launcher in the bundle opens the selected startup scene. Keep `xrack-player` beside `content.xrgame`. It is a local development build for the host platform. The original [prism mesh](samples/prism.gltf) includes articulated wings and five glTF clips. It shares the repository's MIT or Apache-2.0 licensing.

### Project panel

Click the scene name at the top left. ★ marks the startup scene and a dot marks a modified document. Create a new scene or duplicate the current one, then select a row to switch. Each scene retains its selection and independent undo history. Save writes the active scene, new scene files, the entry point and new asset dependencies. Save changes in other existing scenes separately. **Export project** and **Build desktop game** include all open drafts. A standalone map has no catalog on disk until you export a project.

Drop trusted local models into the import area. Use the arrows to preview models and see source dependencies, animation clips and scene usage. Apply a model to the selected objects through `Visual`. For an opened project, saving copies new dependencies inside a fresh subdirectory, checks re-import and updates the manifest. In standalone map mode, export the project to keep the asset list. A new source with the same basename receives a distinct persisted key. Dropping the same path twice is rejected. Keep textures and material files under the model directory.

### Share a skill between actors

1. Give the source actor Attributes and Skill. Optionally add EffectChain for shared secondary effects.
2. On a different actor add Skill and SkillLink. Set the source field to the first actor. Keep the cast target on the second actor.
3. Enable Local cost on SkillLink to use the second actor's cost. Other unchecked fields follow the source. A local EffectChain takes precedence, including an empty chain.
4. Start Play. A source without an independent Skill prevents startup. Checkpoint restore rebinds the source by placement ID.

To time feedback independently of casting, add CueTrack and fill in its markers. Pick a pose and a frame, use a positive period for repeating cues and leave node at zero to match every state with that pose. Feedback and Animator supply the event endpoint and state clock. See [shared skills and feedback](../../docs/game-development.md#share-skills-and-synchronize-feedback).

### Skill trial

Click the arena floor to move. Q or **Cast** uses the spawn actor's configured skill. The blue companion adds a temporary shield and the opposing sentinel approaches before casting. Reduction, shield absorption and remaining health are reflected in the simulation. R restarts, P pauses and F6 moves to the next scene. A scene change starts a fresh simulation and preserves the paused state. Use F5 and F9 for scene-specific progress.

Select the sentinel and open **AI**. Each priority row is a condition followed by a task. Click a condition or task to cycle it. Select a row number to inspect its fields and move, disable or remove a rule. The first successful row wins while the rule list is active. A connected graph takes precedence when attached. During preview the active row is highlighted. **Animation** opens the fixed state diagram. Select a node to edit its glTF clip name or change the blending and cue tick settings. Clips must be present in the assigned model.

**ECS Diagnostics** shows the most recent CPU timing recorded for each system, the selected entity's component list and recent rule, animation and skill events. Run a step after opening the panel to collect samples. Timing excludes rendering, GPU work and window presentation.

### Connected behavior and animation graphs

1. Select #2 sentinel, open **AI** and click **Edit nodes**. The editor previews the current enabled rules. **Enable graph** stores an independent `DecisionGraph`. Removing that component restores the earlier rule list.
2. Drag a node by its body, click **›** on its output and click a destination. Clicking the same output again cancels linking. Select the source and use **Toggle link** to inspect a wire, raise its priority or disconnect it. **Set entry** chooses the starting node. Edits are undoable.
3. A selector tries outputs in priority order. A sequence continues while checks succeed. A condition uses its first output on success and its second on failure. An action ends evaluation. Unconnected nodes are inactive. Duplicate wires, missing endpoints, self-links and behavior cycles are rejected.
4. Open **Animation** then **Edit nodes** to create a `MotionGraph`. Choose a state to see its outgoing links. Select a link to edit its guard and blend duration. A link can match its destination pose, test a specific pose input or fire after a number of ticks. Animation loops are valid and advance one edge per step. New nodes can point at other clips from the model. The source five-state configuration stays available after the graph is removed.
5. All three graph types allow up to 64 nodes and 64 links within the component field budget. Large rule lists can exceed the conversion budget. In that case keep the original rules or shorten the list first.

### Effects, spawning and camera controls

The arena hero has a named `focus` attribute in `StatSheet`. Q deals damage and applies a second effect from `EffectChain`. The additional shield is 5 plus 50% of the adjusted focus value. Open **AI** then **Attributes** or **Effects** to inspect the values. The complete chain must pass validation before it consumes mana.

In preview, **Spawn copy** creates an independent root and duplicates the complete authored hierarchy beneath it. Recycling or keeping the root operates on the tree. See [scene tiles](../../docs/game-workflows.md#spawn-and-paint-a-hierarchy) for interactive painting. **Recycle** retires the selected runtime copy. The pool accepts up to 128 copies and rejects a removal that would leave dangling references. G creates a player copy. With multiple player actors, clicking the floor sends a formation order to up to 64 members. The planar mesh uses the terrain water and rock mask and refreshes blocking body footprints. The crowd solver reserves local motion each tick. An unreachable formation slot rejects the order. Individual patrols still follow authored waypoints.

In 3D edit mode open **View** to orbit, pan, zoom, frame the selected object or reset the view. In move mode drag the colored X, Y and Z tips to constrain motion. Vertical moves use the existing integer height field and apply to the whole subtree. Drag horizontally or vertically in rotation mode for yaw or pitch. The appearance inspector also exposes roll.

During preview **Reload logic** imports changes to already attached skill, attribute, behavior and animation configuration from the same map file. It preserves live poses, timers, spawned actors and the running clock. Unsaved drafts, invalid graphs, structural edits and component additions or removals reject the reload. Rust code changes still require recompilation.

## Open a native scene or a Tiled map

```sh
bazel run --config=fast-ui //examples/game-editor:editor
bazel run --config=fast-ui //examples/game-editor:editor -- --map "$HOME/level.xrscene" --asset "/absolute/path/grove.glb"
```

The default file is `~/xrack-level.xrscene`. A missing file starts with a small editable example. **Save** creates the file. The editor checks for external changes before overwriting a loaded file. Use an absolute path with Bazel. Repeat `--asset` for additional local models. The importer supports glTF, GLB, Wavefront OBJ and grayscale PNG heightfields. Give each model a unique filename. Use trusted files and keep referenced textures beside the source.

- Click a marker or hierarchy row to select it. Drag a marker in 2D or a model in the orthographic 3D view to move its entire subtree. Spatial objects use parent-local decimal coordinates. Map points use integer pixels.
- Choose **Set parent** and click the new parent. **To root** detaches the selected node. Reparenting preserves world positions. Deleting a parent promotes its children to root nodes.
- Pick a class in the library and click the board, or drag an entry directly to the board. The map stores the filename as the object class. Reopen with the same asset list to render those models. Missing models use proxy geometry.
- Choose **New prefab** to capture a selection and all descendants. Place the new library entry again to create linked copies. **Apply shared** promotes class, position and component field overrides while preserving local differences. **Reset** resets a copy and **Unlink** preserves its points. The original parent relationships are copied at placement time. Later hierarchy changes stay local to each instance.
- Switch to **3D Edit** to select by projected center and drag parallel to the XZ plane. Use the 2D board for precise placement. Ctrl or Command + Z undoes an edit. Shift adds redo. Ctrl or Command + S saves and Escape cancels.

## Preview and export

Choose **Properties** and use the arrows to browse the registered components. Edit a value by typing and leaving its field, stepping it or toggling a boolean. The first edit adds the component. Scroll the property list or use ↑ and ↓ to jump through field groups. Click a marked ↺ field label to restore its inherited prefab value or the component default. **Add component** applies defaults and **Remove component** clears the record. Invalid values leave the previous document and undo stack intact.

| Component | Preview behavior |
| --- | --- |
| `Motion` | Horizontal speed, height and gravity |
| `Appearance` | Visual yaw, uniform scale and spin in degrees per second |
| `Collider` | Sphere or cube, radius or half side in centimeters, and restitution as a percentage |
| `Patrol` | Loop, ping-pong or one-way travel, speed and an ordered list of relative waypoints |
| `Behavior` | Trigger, action, object reference and optional deadline |
| `Visual` | Model override by logical asset name and three RGB channels |
| `Attributes` | Maximum health and energy, power, armor and energy regeneration |
| `Skill` | Damage, healing, shielding or empowerment, with a target, range, mana cost and cooldown |
| `Brain` | Ordered selector of condition/action sequences and movement speed |
| `Animator` | Five clip bindings, transition length, stride interval and event marker |
| `DecisionGraph` | Connected selector, sequence, condition and action nodes |
| `MotionGraph` | Per-edge guards and blend times, custom clip nodes |
| `EffectChain` | Ordered secondary effects with recipient and scaling |
| `StatSheet` | Named integer attributes with additive and percentage modifiers |

### Search and edit components

Click **Properties** (or **＋ Component** in 3D), then **Find**. Search the Rust registration name or a top-level field label. ◆ marks attached components. Click a result to inspect it and use **Add component** to attach it. `Behavior` requires `Motion`. The editor adds a missing dependency automatically and refuses to remove a dependency that is still required.

In **Multi** mode, click additional hierarchy rows. Numeric steps adjust each object's previous value. Entering a value assigns it to every selected object. The history records the group as a single edit, and one invalid target rejects the entire operation. Use **Copy component** and **Paste component** to copy an attached record. The clipboard lives only in the current editor process. Horizontal translation also works on groups. Rotation, scale and reparenting use the primary selection.

Rust hosts can register their own compiled types and dependencies at startup with `studio::open_with` or `studio::open_project_with`. They must register the same types when reopening a project. A stock player has only its built-in Rust components.

### Debug and resume

During preview, **Debug** pauses the simulation and reads values from the ECS. Adjust a mounted field and use **Step** to see the result. Fields requiring physics reconstruction and horizontal speed under another movement controller stay locked. Resuming exits live editing. Stopping discards the simulation, including live overrides, and returns to the original draft.

**Save game** or F5 writes a sibling `.xrsave` file. **Load** or F9 restores it paused. Saves include the patrol cursor, manual movement goal, pose and velocity. A different map revision, missing object, invalid payload or damaged save is rejected. Preserve or move an older save before using the same slot for a different map revision. A checkpoint does not replace the source map.

**File → Auto reload** checks the map and existing declared model inputs twice per second while editing. Background model imports use the Tokio asset workers. The last valid model stays visible on failure. External map edits replace a clean draft only. The editor pauses monitoring during preview. Reopen with the updated asset list when a model introduces a new dependency.

### Behavior example

The orange guide (ID 12) in the sample waits 15 ticks and then follows the blue patrol (ID 11). Select `Behavior` to change the trigger between start, delay and proximity. Actions include idle, movement to a coordinate and following an object. The optional deadline is an absolute simulation tick. Turn it on to expose its numeric value. Entity reference buttons cycle through the other scene objects and an unassigned value. Use a root object with zero horizontal speed, without gravity or a patrol on the same object.

### Author a patrol

Open the bundled example with both the map and its local mesh.

```sh
bazel run --config=fast-ui //examples/game-editor:editor -- --map "$PWD/examples/game-editor/samples/patrol.xrscene" --asset "$PWD/examples/game-editor/samples/beacon.obj"
```

Select the spawn object (ID 11), open **Properties** and switch to `Patrol`. Objects 3 and 10 use `Visual` references to the same original beacon mesh. The sample geometry and material are distributed under the repository's MIT or Apache-2.0 terms.

1. Select an object, choose **Properties** and switch to `Patrol`. **Click to add waypoint** starts a route from scratch. **Add component** gives you two starter points.
2. Click in the 2D or 3D view. Each point uses integer X and Z offsets from the object's authored origin. Press Escape to finish placing points.
3. Click a numbered point to open its fields or drag it to change its position. Each release is one undo step. Use **Earlier**, **Later** and **Delete point** to change the order. Dwell times use 50 Hz simulation ticks.
4. Use the arrows at the bottom of the inspector to return to the first page. Click the mode to cycle choices. A loop returns directly to the start, ping-pong retraces the route, and one-way travel ends at the final point.
5. Start **Play**. A route temporarily takes priority over horizontal speed. A manual ground order takes over for the rest of that preview. A dynamic gravity body cannot also follow a patrol. Routes use straight segments without automatic obstacle avoidance.

### Models and component schemas

For `Visual`, click the model value to cycle through imported keys and the default model. Color channels use 0 through 255. Missing references are checked across both placements and templates before play and export. A reference never opens an arbitrary file. Supply model sources using `--asset` or open a portable project.

Collider records require schema 2 and use the shape choice. A mismatched schema fails validation without modifying either the draft or its source file.

In **3D Edit**, choose **Move**, **Rotate** or **Scale**. Drag on the model to preview the change. Horizontal movement adjusts yaw or scale. Releasing inside commits a single edit, while Escape or releasing outside discards the preview. Translation moves the subtree. Appearance edits apply to the selected visual only. **Show colliders** overlays collision proxies and their projected outlines. Radius stays independent of visual scale.

**Play** creates an isolated world at 50 Hz. Click the ground to direct the first root named `spawn` without gravity. P pauses, **Step** advances one tick, R restarts and Escape returns to the draft. Bodies with gravity are dynamic. An explicit collider without gravity follows its entity as a kinematic body. Gravity defaults to a 40 cm sphere without a collider record. The floor is flat. Gravity on child entities and heightfield maps is rejected.

**Export project** writes the current draft beside its map in a new `.xrgame` directory. Export includes the scene, a JSON manifest and all imported models with their declared inputs. Dependencies must be inside the model directory. Existing destinations are refused. The portable data can be opened with a compatible editor built for the target platform.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
"$editor" --map "$HOME/level.xrscene" --export "$HOME/demo.xrgame"
"$editor" --project "$HOME/demo.xrgame" --check 100
"$editor" --project "$HOME/demo.xrgame" --play
"$editor" --map "$HOME/level.xrscene" --export "$HOME/demo-desktop" --bundle
"$HOME/demo-desktop/xrack-player" --check 100
"$HOME/demo-desktop/xrack-player"
```

For imported models, repeat the `--asset` arguments on export. The `--bundle` option copies the current native executable beside `content.xrgame`. Keep both together when moving the folder. The player runs the editor's motion systems and bundled scene. Custom Rust gameplay needs its own host. Build the executable on each target and handle platform dependencies, signing and distribution separately.

This editor is independent of the Ironwood ruleset. A [Tiled point scene](../../docs/game-development.md) has one unshifted object layer. Open [Ironwood Studio](../ironwood/README.md#author-a-melee-match-in-xrack-studio) for mirrored placement, terrain painting, skill tuning and game-specific reachability checks. Keep an original copy when changing game-authored maps in the general editor.

```sh
bazel test //examples/game-editor:studio_test //examples/game-editor:export_test
bazel test //examples/game-editor:gpu_test
```

The GPU test builds a scene with 77 tiled surfaces and 24 multi-material models, waits for the GPU batches to replace their source instances, then switches to a sloped level with a capsule motor. It checks the registered instance counts, voxel updates, draw submission, removal of the previous scene's render extensions and the character's climb. The runtime test also covers a stopped capsule, fast uphill motion into a wall and the return downhill.

To save the two GPU frames and an 18-frame CSV, run the built test from the repository root with a writable capture directory. The CSV counts accumulate across the sample and do not measure frame time.

```sh
bazel build --config=fast-ui //examples/game-editor:gpu_test
capture=$(mktemp -d)
IRONWOOD_CAPTURE="$capture" "$(bazel info bazel-bin)/examples/game-editor/gpu_test" \
  --exact generated_package_preserves_viewport_registrations_and_physics
ls "$capture"
```

By default this check creates its own temporary project. Set `XRACK_CAPTURE_STUDIO` to a matching installed fixture with the same `stream` and `motion` scenes to test the packaged assets.

## Roads, packages and collaboration

For a live map authority and connected editor processes, see [shared map sessions](../../docs/live-sessions.md#shared-map-editor). The `--serve-map` option persists edits to the named map. Use `--project DIR --serve-project ADDRESS` to share scenes and automatically publish validated model changes. Join with `--join ADDRESS --scene NAME`. Use `--tls-dir` on both ends and `--accounts` on the server for certificate-bound editing permissions. Keep plaintext services on a trusted network.

Use [authenticated asset transfers](../../docs/live-sessions.md#optional-editor-uploads) to fetch an existing file with `--fetch-asset` and submit changed blocks with `--push-asset`, `--asset-file` and `--base-file`. The project host must opt in with `--allow-uploads`. Model import and version checks happen before replacing the server file.

In **2D Layout** select a root marker and choose **Link lanes**, then click another root. Each edit creates a one-way road. **Cells and roads** draws the grid and open links with direction arrows. The grid uses 128 Tiled pixels and coarsens for very large source layouts. The fitted editor preview has its own scale. Undo and redo work on the entire link operation.

Edit the `Junction` component to change the mode, speed limit, phase, conflicts or parking spaces. Add `Traveler` to an independent actor and set its start, goal and optional daily visits. On Play the preview bakes the graph and checks references. The editor clock uses 50 steps per simulated minute for schedules. Assign one movement controller per actor. `Vehicle` and `CharacterMotor` have their own collision bodies. On authored terrain, physics uses a fixed Rapier height field created from the signed full-resolution samples and scaled to the map. Visual LOD transitions and surface paint cannot change collision. Capsule placement accounts for radius and segment length. The floor of a flat scene remains a fixed box. `Sequence` controls timed cues and facts. The session log records cues and saved sessions retain the active track and facts.

### Publish a content update

Run these commands from the repository root. Choose fresh output directories. First create a standalone content tree and a complete bundle.

```sh
bazel run //examples/game-editor:editor -- --new /tmp/scene-src --template arena
bazel run //examples/game-editor:editor -- --project /tmp/scene-src --cook /tmp/full-build
bazel run //examples/game-editor:editor -- --install /tmp/full-build --export /tmp/release-v1
```

After editing the source project, publish the files whose fingerprints changed and assemble a fresh release. The earlier installation is preserved.

```sh
bazel run //examples/game-editor:editor -- --project /tmp/scene-src --cook /tmp/update --previous /tmp/full-build
bazel run //examples/game-editor:editor -- --install /tmp/update --base /tmp/release-v1 --export /tmp/release-v2
bazel run //examples/game-editor:editor -- --project /tmp/release-v2 --check 240
```

`--profile` sets a target and converter revision key. Changing it forces a full payload. The portable packager copies validated files and preserves their formats. For parallel indexing use [CookIndex::shard and merge](../../crates/xrack-assets/src/cook.rs). Missing jobs, duplicate keys and inconsistent shared inputs fail the merge. The content fingerprint is for change detection. Use a trusted distribution channel.

### Offline map merge

Use a common ancestor and two edited maps. Write the result to a new file.

```sh
bazel run //examples/game-editor:editor -- --ancestor /tmp/base.xrscene --map /tmp/mine.xrscene --merge /tmp/theirs.xrscene --export /tmp/merged.xrscene
```

The merge accepts independent position and component edits on a shared roster. Conflicts identify the affected object. Topology changes and changes to unsupported incoming Tiled metadata need manual review. The editor validates the merged map by starting a private simulation before writing it.

See [streaming and simulation](../../docs/open-world.md) for engine APIs and the headless workload.

### Masked clip layers and roads

In the animation workbench, select a clip and joint, then open **Layers** in the viewport. Choose Additive, Blend or Override and adjust weight in ten-point steps. The preview isolates the selected loop over the actor's idle clip when available. The layer is stored on the actor's Animator through the reflected AnimationLayers component. The quick editor changes only the first continuous normal-speed loop for that joint and clip. Pose triggers, envelopes and timed layers remain available in the component inspector. Use Undo or Redo to review the edit.

Grading a road or painting a road, bridge or water surface clears decorative instances from newly covered cells in the same undo transaction. Existing pavement and the remaining vegetation are preserved. Saving and publishing regenerates the affected foliage proxy data from the retained source instances.

### Automate a hierarchy edit

A process plugin can return `Change::Reparent { id, parent }` for selected scene objects. Include the new parent in the selection or use None to detach. Studio preserves the world transform of spatial objects and validates the complete draft before replacing it. A hierarchy cycle, missing actor or out-of-selection target rejects the entire reply. A failed later change cannot commit an earlier rename or transform.

# XRack game editor

[Open an independent Cargo game](../../docs/cargo-game.md) to manage Rust dependencies and inspect the running ECS.

XRack exposes two game packages. [xrack-game](../xrack-game/) owns world
data, the ECS application, native module declarations and scene reconciliation.
This package supplies the authored runtime, [IPC](IPC.md) and the optional
[Studio desktop library](src/desktop/mod.rs). The [application](app/lib.rs)
and [independent game client](app/connected/mod.rs) live here. The launchers use the
[shared template catalog](../../templates/). The [example host](../../examples/game-editor/)
demonstrates custom project factories and game-specific modules.

## Run Studio

Open [Game sessions](../../docs/game-sessions.md) to try the Field kit, a four-scene project with its own HUD, portable inventory, script traces and player packaging.

For [ray diagnostics](../../docs/ray-tracing.md) launch with `--ray-tracing auto --ray-debug instances`.
The project preview inherits the launcher selection. In the 3D view,
open **View** and cycle **Project settings**, **Low**, **Medium**, **High**
and **Ray tracing**. The preview overrides do not dirty the scene or change
the exported player. Low and medium use 60% and 85% linear resolution.
High enables screen reflections and high-quality screen GI. Ray tracing
requests the per-view backend. The timing readout requests a new sample every
500 ms and distinguishes incomplete or unavailable timestamps from a valid
GPU duration. A process-wide `--ray-tracing off` takes precedence.

```sh
bazel run //:studio
bazel build //:studio
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
project="$HOME/FirstWorld.xrgame"
"$studio" --new "$project"
"$studio" --inspect-project "$project"
"$studio" --audit-scenes "$project"
"$studio" --project "$project" --check 120
"$studio" --project "$project"
```

Choose a fresh folder for `--new`. Its default is an empty scene. Run
`"$studio" templates` to list the embedded starters or `"$studio" new MyGame.xrgame --template arena`
to create a playable project. The `new` subcommand defaults to `basic`, as in the CLI.
The project center opens scene projects and reports the entry path of a source
project while keeping the current scene open. On macOS, build a relocatable development app in a fresh output
directory with `bazel run //crates/xrack-game-editor:package_macos -- "$HOME/StudioBuild"`.
The package uses a local ad hoc signature and does not include notarization.

**File** opens the project center. Use it to create a project, open a map
or search recent entries by name or path. Pin keeps a project near the
top and Remove only forgets that entry. Up to 16 entries are stored next
to the desktop language preference. History never grants permission to
run an executable. For a `game.json` project, choose the matching trusted
host explicitly in the file picker. The game opens in another Studio
window. The current draft stays in the original window.

Use **Save draft** to checkpoint pending scene edits. **Restore draft**
leaves the saved scenes unchanged until you save. If another editor
replaces the recovery file while a prompt is open, reopen the project
to review the latest checkpoint. A recovery file from a different
project revision cannot silently replace an open scene.

Use Ctrl/Cmd+K for Quick Find and Ctrl/Cmd+Shift+P for tool search.
A leading `>` restricts the search to workbench tools. The search accepts
the localized page title and English keywords such as `collision`,
`retarget` and `shader`. Enter opens the first match.

### Personal workspaces

Open **Layout** and start with Level editing, Quad, Content creation or
Wide viewport. Toggle the side panels or enable docking and drag the tabs.
Use **Float monitor** for the separate monitor window. The pop-out button
next to **Details** opens a second inspector that follows the selection.

Enter a name and choose **Save current**. Each project or standalone map
can hold 12 layouts. Names are trimmed, unique ignoring case and limited
to 48 printable characters. Apply a saved layout to restore panel widths,
tab groups, splits, floating panel placement and the open monitor and
properties windows. Rename keeps the saved arrangement. Overwrite captures
the current arrangement and requires confirmation, as does removal.
**Previous layout** switches back after applying a saved arrangement, a
built-in preset or defaults. This return point lasts for the session.
Resetting the active layout preserves saved entries. Workspace changes
do not add scene undo steps.

### Editing a selection

Open **Properties** and select a component. The inline inspector gives
the property list the available height. **Quick add** brings back the
asset palette. Use **Back** to return. The **Edited** filter combines
with the field search and shows overrides of defaults or prefab values.

When several objects differ, **Multiple values** marks the field. Enter a
value to apply it across the selection, or use the numeric step buttons
to change each object relative to its own value. Mixed toggles and choices
use the primary object's next value for the group. Reset resolves each
object's inherited value separately. One Undo restores the whole change.
An invalid edit leaves the other selected objects unchanged.

### Project search

Use `#` to find scene objects across levels, `.` to find components,
`/` to find scenes, `@` to find models and `!` to find extensions.
Object labels, hierarchy order and component names are indexed on demand
per scene revision. Repeating a query reuses that index. Editing,
undoing, redoing or replacing a scene rebuilds its entries when needed.

**Project inspection** checks the scene catalog, file presence, recovery
marker and native module compatibility. For independent games it reports
the selected level, schema and required capabilities without starting
the host. Read the JSON properties for compatibility errors. Use
`--check` for a full simulation check. If a project uses a native
module, open it with a compatible registered host. The [example
launcher](../../examples/game-editor/main.rs) shows how to supply trusted
modules and templates to the same desktop application.

| Consumer | Bazel dependency | Cargo features |
| --- | --- | --- |
| Native game without authoring integration | `//crates/xrack-game:xrack_game` | `xrack-game` |
| Windowless simulation without the renderer | `//crates/xrack-game-editor:headless` | Bazel only |
| Game host | `//crates/xrack-game-editor:xrack_game_editor` | default |
| Embedded Studio library | `//crates/xrack-game-editor:desktop` | `desktop` |
| Standalone Studio executable | `//:studio` | Bazel only |

Both editor targets compile the same crate. Choose one per executable.
The default build does not compile the Studio component or window tools.
The desktop build uses the generated UI. The native simulation and editor
use the standard XRack DSL pipeline. See [build prerequisites](../../docs/development.md)
for the generated parser and MLIR bindings. For the optional Cargo desktop
check, also set `XRACKC` to the locally built XRack compiler.

## Editing the Studio interface

Run `bazel run --config=studio-iterate //:studio-dev -- --project "$project"` from
the checkout. The generated Rust facade exposes Studio's typed properties
and signals. Saving an imported control such as
[controls.xr](ui/studio/controls.xr) reloads the live UI while the host
keeps the current document and undo history. Rebuild for Rust changes or
changes to the host-facing interface. The development host snapshots visible
rows for the interpreter. Use `//:studio` for the generated UI, large-scene
performance checks and standalone player packaging.

The live host caches parsed source trees per window. An edit still resolves
imports, type checks and optimizes the document. The in-process compiler
hands verified MLIR bytecode to the UI thread. External compiler output
keeps the text validation path. If an edit fails, the previous UI stays
active until the next successful save. To exercise the watcher and verify
that edits and undo survive a reload, run
`bazel test --config=studio-iterate --test_output=all //crates/xrack-game-editor:studio_live_test`.

The [entry component](ui/studio.xr) composes the modules in [ui/studio](ui/studio/).
The [terrain tools](ui/studio/terrain.xr) own the region picker and the terrain
and foliage controls. The [layout menu](ui/studio/layout_menu.xr),
[layout cards](ui/studio/workspace.xr) and [Play inspector](ui/studio/play_inspector.xr)
compile independently. [Common buttons](ui/studio/controls.xr) and
[list rows](ui/studio/rows.xr) also have separate build targets.
The [project panels](ui/studio/project.xr)
contain asset browsing and extension management. They forward edits to the
same Studio session so undo, saving and selection use one history.
[bindings.rs](src/desktop/bindings.rs) owns UI connections,
[command.rs](src/desktop/command.rs) applies actions and
[presentation.rs](src/desktop/presentation.rs) projects state to the viewport.
Both hosts use the same editor session and XRack DSL.

### Compact local builds

Use `--config=studio-iterate` for frequent local edits. This builds on
`studio-local` and compiles just the local and live desktop and application
crates at Rust optimization level zero. It leaves engine optimization and
the ordinary embedded Studio library unchanged. Use a regular optimized
build when measuring runtime performance.

On macOS, use `bazel run --config=studio-local //:studio` or
`bazel test --config=studio-local //examples/game-editor:studio_test` when
disk space or the link step limits iteration. This configuration enables
`fast-ui` and drops private symbols at final link time for the selected
Studio binaries and tests. Symbolic backtraces can lose names. Use the
default configuration for debugging and release measurements. Other
platforms use the regular fast UI settings.

## Native scenes

Studio projects use catalog version 2 and one `<level>.xrscene` document per
level. New levels start with a spatial spawn at the origin. The editor does
not upgrade older project directories. A standalone Tiled map can still be
opened explicitly for point-based games. A game host keeps control of its own
file format and exchanges its projection through the host protocol.

The [scene codec](../xrack-game/src/map/document/mod.rs) stores each stable ID,
label, parent, components and exactly one spatial representation. A
`space.local` record holds XYZ translation in scene units, Euler angles in
degrees and three positive scale factors. A `space.point` record holds XY
pixels for a map object. The optional grid defines the 2D working surface.
The position of a 3D node is independent of the grid bounds. Its map pin is
computed when loading the document and never serialized as a second position.

```rust
use xrack_game::{map::WorldMap, scene::SceneTransform};
let mut scene = WorldMap::new_scene()?;
let crane = scene.place_3d("crane", None, SceneTransform::at([512.75, 0., -389.]))?;
let hook = scene.place_3d("hook", Some(crane), SceneTransform::at([0., 8., 0.]))?;
scene.translate_3d(&[crane, hook], [0.25, 0., 1.])?;
let bytes = scene.to_scene()?;
let reopened = WorldMap::from_scene(&bytes)?;
assert_eq!(scene.world_pose(hook)?, reopened.world_pose(hook)?);
```

Drop a model or spatial prefab into the 3D viewport. Unsnapped placement
preserves the ray intersection. Select a map object and click **3D transform**
to give its hierarchy local transforms in one undo step. Reparenting preserves
world position. An operation requiring shear fails without publishing a partial
change. Use `instantiate_3d` to place the first prefab root at a world position.
Moving a whole spatial instance changes its frame and preserves child overrides.

### Indexed scene files

A native level can contain up to 262,144 objects within 128 MiB. Studio keeps
up to 4,096 objects in plain JSON when the result fits in 2 MiB. Larger
object sets use an indexed UTF-8 container in the same file. It has a short
format signature, a directory, scene settings and separately checksummed
JSON pages. Cells are signed 128 m squares on the XZ plane. A dense cell
can span multiple pages. Each page holds at most 256 objects and 4 MiB.
Use `WorldMap::from_scene` for either representation.

The [archive reader](../xrack-game/src/map/document/pages/mod.rs) can seek to a
cell directly. A node whose parent belongs to another cell carries a cached
world transform. Full loading reconstructs the original object order,
resolves local transforms and checks the cached results. A normal open retains the whole authoring document. A cell checkout keeps
only the selected pages and their hierarchy dependencies in the editor. Its large
single-camera 3D view skips off-screen spatial markers. The selective reader
does not change the network packet or save-game budgets.

```sh
bazel run //examples/game-editor:world_bench -- --scene-objects 100000 --scene-out /tmp/city.xrscene
bazel run --config=studio-local //:studio -- cells /tmp/city.xrscene
bazel run --config=studio-local //:studio -- cells /tmp/city.xrscene --x -32 --z -16
bazel run --config=studio-local //:studio -- edit-cell /tmp/city.xrscene --x -32 --z -16 --radius 1
```

Choose a fresh path. The benchmark checks a complete round trip and reports
object creation, file writing, index opening, a single read and full loading.
The last three columns measure checkout, moving one object and saving the
edit, and the bytes appended. An independent full read must equal the
expected scene. These measurements exclude rendering. Generate a large batch with
`WorldMap::place_many_3d` to validate once and publish all rows together.
The Tiled adapter retains its own 2 MiB and 8,192 point limits.

### Editing a cell

Choose **Tools → Assets**, enter the signed X and Z coordinates and choose
**Open cell**. Pick an indexed scene. The new window has a separate history
and recovery location. You can also call `MapFile::open_cells` in Rust.
The reader follows parent and prefab membership links in both directions.
Independent roots in one instance stay together across cells. Layer membership
is filtered to resident actors. Saving pages leaves global layer metadata intact.
A checkout with unresolved global dependencies needs a wider region or a
full open. Edit global settings, terrain and prefab definitions in full mode.

**Save** writes only replacement pages for changed groups. An object can
move into an occupied cell without rewriting its unrelated pages. The
[append protocol](../../crates/xrack-game/src/map/document/pages/edit.rs)
stores a checksummed directory, writes the page data, syncs, and seals each
revision. It rejects stale writers. The reader ignores an incomplete final
append. A normal full-scene save compacts the file. The 128 MiB budget
includes edit history on disk. Avoid editing the same file in two windows
unless you plan to reload one of them.

### Transform tools and portable prefabs

In **Tools → Transform**, cycle the pivot between individual origins, the
active object, the selection center and a custom point. Enter XYZ and use
**Set pivot** to pin a world position. Drag with Rotate or Scale, or use
**Rotate 90°**. **Drop to ground** moves the roots to the terrain height.
**Follow terrain** repeats that adjustment on horizontal drags. When the
scene has no terrain the ground plane is Y = 0. Use **Vertex snap** to drag a vertex close to a vertex on another visible
mesh. The pick radius is 12 logical pixels. Rotation handles use the same
projected ring paths for rendering and dragging. Imported mesh picking uses
the displayed transform and current pose, including clip blends, layers,
joint overrides, skinning and morph targets. Picking and vertex snapping
share the sampled triangles within a mesh query. Rendering stays on the GPU.
For objects
without imported models, sphere and box colliders can be picked directly.

In **Tools → Prefab**, export the selected definition to a new `.xrprefab`
file. An unlinked selection exports a private capture of its hierarchy.
A linked selection exports the template, including variant bases and nested
templates. Make a named variant to include instance changes. Keep referenced
models, textures and clips available under the same keys in the destination.
Import the file, then click in the viewport to place the instance. Matching
definitions are reused. Conflicting names and external scene references
are rejected.

When you import a prefab inside the open project, Studio records its relative
source and baseline. A source outside the project is imported as a snapshot.
In **Tools → Links**, check for changes or unlink a selected source. Updates
merge unchanged fields and keep instance overrides. When both sides change
a default, inspect the conflicting field paths and choose **Keep local changes**
or **Use incoming changes**. A decision applies to the displayed revision.
If the source or scene changes, review again. Stable source member IDs allow
inserting, reordering, reparenting and removing members. Matching objects
keep their IDs in variants and placed copies. The editor remaps reference
slots and nested attachment points. Local hierarchy conflicts, edited
members marked for removal and dangling references block the transaction.
Keep the root anchor and the set of nested dependencies stable.

The three **Apply** buttons copy only the prefab root's material graph,
animation components or particle effect into the selection. They leave
the destination transforms and other components intact. Validation runs on
the draft before the editor creates a single undo step. Use a material graph
on the source itself for material transfer. A material instance referencing
another actor is local to its project.

[SceneTransform](../xrack-game/src/scene.rs) supplies matrices for the ECS
loader, viewport, physics pivots and static content import. Custom registries
need to register `xrack_game::scene::SceneTransform` under
`xrack_game::scene::TRANSFORM`. Studio includes it in the built-in registry.

Use `--audit-scenes` with a Studio project directory or one scene file to
print JSON without starting a window or a game host. Invalid input returns
a failing exit code. Each scene reports hierarchy depth, counts by transform
kind, object-origin bounds and 128 m cell occupancy. The report lists
out-of-map origins separately from mismatched map pins. Bounds exclude mesh
extents. The command reads Studio maps, while `--inspect-project` also
supports independent game manifests.

Run `bazel test --config=fast-ui //crates/xrack-game:game_test //crates/xrack-game-editor:studio_live_test //examples/game-editor:studio_test`
to exercise the runtime, the source watcher and the generated UI.

## Standalone asset editors

For 2D artwork, skills and effect graphs, open the
[Atelier production tools](../../docs/atelier-production.md). The
`xrack-studio atelier` subcommand accepts the same arguments as
`xrack-atelier`. Use **Ctrl+Shift+P** to review a batch, trace project
references or inspect a simulation interval.

**Tools → Assets** opens independent editors for material graphs
(`.xrmaterial`), animation curves and clip maps (`.xranim`), particle systems
(`.xreffect`) and four-bus mixes (`.xrmix`). Choose a glTF model for animation preview. Edit reflected
properties, pause playback, scrub or switch clips. Save writes a new file
or checks the last observed contents before replacing an existing file.
Undo and redo belong to that resource. Use the **Apply** buttons under
**Tools → Prefab** to copy a saved resource into the current scene selection.
The resource files and scene copies remain independent.

```sh
bazel build --config=studio-local //:studio
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
"$studio" asset /tmp/Cobalt.xrmaterial --new
"$studio" asset /tmp/Scout.xranim --new --model examples/game-editor/samples/prism.gltf
"$studio" asset /tmp/Mist.xreffect --new --set 'layers[0].rate=68' --check
```

The four AOT targets are `material_ui`, `animation_ui`, `particles_ui` and `mixer_ui`
in this package. Each has its own source entry and generated Rust library.
Changes to a single entry invalidate that library. Shared inspector or
catalog changes rebuild all four. Final linking can still be necessary.

### Audio mixer

Open **Tools → Assets → Audio mixer** or create a preset from the command line.

~~~sh
"$studio" asset /tmp/Dialogue.xrmix --new --set 'buses[0].gain=80' --set 'buses[0].detector=2' --set 'buses[0].threshold=10' --set 'buses[0].ratio=6' --check
"$studio" asset /tmp/Dialogue.xrmix
~~~

The four monitor inputs are music, dialogue, effects and ambience. Click a bus heading, then
**Load WAV** to attach a local effect. For long tracks the waveform shows
source peaks across the entire timeline, aligned with the playhead. The meters
sample up to a second of the processed mix at the playhead after an edit.
Listening continues through the entire track. The editor and CLI export
the full mix in blocks, including the last partial block. The editor renders
long exports on a worker. Closing the mixer cancels its pending work.
The new WAV appears only after the export succeeds. Long imports use
the same temporary PCM cache as scene emitters. Channels
with no file stay silent when any clip is attached. Clearing all inputs restores
the one-second test tones. The green and blue bars show peak and RMS levels
for the processed signal. **Listen**, **Loop** and **Solo** affect monitoring.
Changes to processing keep the current sample offset where possible.

Stereo mode preserves left and right. **Spatial** folds the selected input
to mono and applies equal-power pan, distance and occlusion with a 40 m radius.
**Duck music** selects the dialogue bus as detector on the music bus.
Detector zero uses the same bus. **Bypassed** disables the compressor, filter
and delay sends while preserving gain, mute and routing. **Export WAV** writes
a new 48 kHz stereo PCM file. The mixer preset contains processing settings.
The selected WAV files, solo and speaker positions are session inputs.

In a scene or preset, `AudioMix.extra` adds up to 28 named buses. Set `SoundSource.route` to a name to override its built-in bus. Use `sends` for up to 64 directed routes. Each sends an integer percentage of processed audio, leaving the remainder in the direct mix. Total sends from one bus cannot exceed 100 percent. Unknown destinations, duplicate edges and cycles fail validation. `inserts` run in declaration order, up to eight per bus and 64 overall. Delay sends live on the bus. Detector indices 1 through 4 still refer to the four built-ins. For a packaged example see [Watchtower](../../examples/game-editor/acceptance/rehearse.py).

Use the same processors in a build without an audio device.

~~~sh
"$studio" mix --preset /tmp/Dialogue.xrmix --music music.wav --dialogue voice.wav \
  --spatial dialogue --pan 35 --distance 3 --occlusion 10 --output /tmp/scene.wav
~~~

Select an object and choose **Tools → Prefab → Apply mix**. This stores
a reflected `AudioMix` in the scene as one undoable edit. Studio and the
portable player use the mix on the lowest placement ID, or the default
four buses when none is present. To keep a clip in the project, import it
from **Content browser → Sounds** and [attach a source](../../examples/game-editor/README.md#attach-a-sound-to-a-scene-object).
A custom Rust host can also create an independent processor with
`AudioMix::mixer`.

### Material graphs

Select a node by its header. Drag its header to reposition it. Drag an
output onto a socket or click an output followed by the input. Clicking an
occupied socket with no output selected clears its wire. The inspector
shows the selected node's parameters. Use **Solo node** to check a branch
without changing the saved output. **Set output** changes the entry point.
The runtime material compiler checks every edit before it enters history.
**Texture** and **Normal** load PNGs from the material's folder. Import the
same images in the destination project with the matching `filename.png.xrtex`
keys before applying the material.

Select a color expression and use **Extract** to save its dependency graph
to a new `.xrmaterial`. **Insert function** creates a copy in another graph.
**Wrap** binds the selected node to the first color parameter and redirects
its consumers to the new output. To supply a second argument, click the
second node's output before selecting the first node by its header.

The material instance workbench can save a new `.xrmi` parameter preset.
Choose a parent and **Load preset** to preview its overrides on another
object. The parent reference stays local to the destination scene. Missing
textures and incompatible parameter types stop the import. **Apply** commits
the preview to scene history.

### Animation and particles

Choose the clip, track and axis. Scrub and use **Add key** to sample the
current pose. Drag a key to change its time and value, or use the numeric
fields and **Apply**. The curve supports step, linear and smooth modes.
A smooth translation or scale key has separate incoming and outgoing slopes
in units per second. **Auto tangents** resets just the selected axis. The
blend slider previews the transition to the next mapped clip. The cue marker
uses the animator's 50 Hz action clock. Saving keeps overrides by clip,
source node and channel. The glTF stays unchanged. Applying an edited clip
installs its animator and key overrides in one undo step.

In the rig editor, pin an endpoint with a chain length of two and use
**Pole** to choose the bend axis in model space. The solver applies the
analytic limb pose before enforcing rotation limits and other targets.
In retargeting, select a target bone and cycle **Joint weight** to attenuate
just its rotation in 25 percent steps. At zero the original track is retained.

In Sequencer, select a clip lane and open **Timing**. The in point is in
source frames, duration in timeline frames and speed in percent. Use a
negative speed with a positive in point for reverse playback. Duration zero
continues until the next clip or end of the sequence. **Split clip** cuts
at the playhead while preserving the sampled time in both sections. Move
or copy the resulting keys with the existing multi-track tools.

An effect contains up to eight emitters. The emitter selector cycles through
layers. **Next preset** replaces only the selected layer. Add, duplicate or
remove emitters to build a composite effect.

### Main window AOT iteration

The [Studio build](BUILD.bazel) uses the compiler's
[modular AOT backend](../../docs/development.md#modular-aot-for-a-single-root).
The standalone build has fifteen private UI units, plus the root and
shared declarations. The local launcher uses 61 automatically assigned
panel crates. Components in one file can be compiled independently,
and a new component needs no manual local dependency list.
The [toolbar](ui/studio/toolbar.xr) and [project hub](ui/studio/hub.xr)
own their controls, bindings and event handlers. The main window retains
session state, dialog ownership and project commands. The root keeps
the original `studio_ui` crate name and re-exports the shared record types.
See `studio_ui.rs.units.json` or `studio_ui_local.rs.units.json` beside
the generated files for component ownership and build order.

For short iterations, keep the same target and configuration between edits.

```sh
bazel run --config=studio-iterate //:studio-quick -- --project "$project"
```

This launcher uses compiled Rust for the entire main window. The compiler
emits scalar and string literal values separately. Bazel supplies the
matching table through runfiles. Rebuilding a literal-only edit can skip
both Rust compilation and linking. Restart the app to load the new values.
Keep the runfiles beside this development binary.

On Apple silicon Macs, `studio-iterate` prelinks the stable Rust host into
one dynamic library for `//:studio-quick`. The launcher links the changed
panel implementations against that host. The host owns the compiler, engine
and JSON decoder. This can increase first-build time and disk use. Bazel
builds the host, Rust standard library and panels with one toolchain and
supplies them together as runfiles. Rebuild together after a toolchain
update. Keep using `//:studio` when packaging a standalone application.

Other platforms keep the static host. To compare the two paths on an
Apple silicon Mac, append `--//crates/xrack-game-editor:prelink_host=false`
to the Bazel build options. A host or shared interface edit still rebuilds
the dynamic library.

In local AOT builds the executable registers a native factory for each
panel component used across units. For `studio-quick`, the launcher compiles
the generated registration source directly. A private change such as an
extra button or a different click handler typically rebuilds just the
affected panel and the launcher. The regular local build retains its
separate registration library. The host and parent window can be reused
when their generated inputs remain identical.
The launcher also installs typed functions for eligible scalar root bindings,
including the window size and title. An edit to their expressions can reuse
the desktop host. Changing the root layout tree, a panel contract, a shared
resource or a cross-unit dependency can still invalidate more crates.

Run `python3 tools/profiling/studio_incremental.py --output /tmp/studio-builds.json`
from the checkout to measure this locally. The probe edits a temporary
copy of the editor package and restores the normal build afterward. It
reports server wait separately from build time. Its `worker` field gives
the number of reused semantic and MLIR bodies, Rust fragments, formatted
units and phase timings in microseconds. A null field means that no worker statistics were
reported, for example when Bazel reused all outputs. Use `--fresh` to vary the
key of each measured panel once at setup so the disk cache cannot satisfy
a repeated edit from a previous measurement. This preserves the engine
cache. Add `--static-host` to compare the two linking paths or
`--cold-compiler` to launch a fresh compiler for each code generation action.
Use `--include-root` to measure a main window width condition separately from
panel edits. Inspect the warm samples separately from the baseline, which
includes configuration changes and setup.

To check correctness after changing the compiler or the unit layout, run
the same edits through both the persistent worker and a fresh compiler.

```sh
python3 tools/profiling/studio_incremental.py --verify-generated --include-root --output /tmp/studio-parity.json
```

This uses the actual Bazel action arguments and a new output directory per
request. It compares every source, value table, manifest and asset pack
byte for byte, and records which files changed since the previous edit.
Time builds separately, since verification runs both compilers.

For a self-contained binary use `bazel build --config=studio-local //:studio`.
It links a small values crate into the launcher. The default optimized build
and embedded editor API keep literals in generated code. The live host
continues to interpret .xr sources and supports watching files in place.

The first worker request populates the [compiler session](../../docs/development.md#incremental-aot-sessions).
Subsequent edits can reuse checked component bodies, raw MLIR operations
and Rust fragments. Cross-component checks and resource resolution still
run. The optimizer runs on the entire module whenever its input changes.
Use the Bazel profile to see which Rust crates were rebuilt.

## Gameplay authoring

Follow [Studio workflows](../../docs/game-workflows.md) for stateful XRack actor
sources, independent hierarchy copies, scene files, tile painting, motion
libraries, per-peer field visibility, process extensions and WebAssembly releases.

In the actor blueprint's source view, select **MLIR** to analyze the current
draft without applying it. The report shows the operation count before and
after compilation, the number of passes with changes and compiler time.
Each source row shows its pass-wide additions, removals and modifications.
Select a row to return to the corresponding source line. Editing the draft
closes the previous report.

The [level guide](../../examples/game-editor/README.md#paint-a-map-in-2d)
covers image import, autotiling, sprite playback, camera framing and touch picking.
[Game data](../../examples/game-editor/README.md#edit-gameplay-data) opens
the reflected property table, skill trial, input monitor and dialogue editor.
Use [Input actions](../../examples/game-editor/README.md#configure-local-controls)
to bind keys and gamepads and preview movement. [Choose a controller](../../docs/game-development.md#choose-a-controller)
for a top-down board, a side-view level or a 3D character.
The [same action names](../../docs/game-development.md#named-actor-actions)
are available in actor scripts and Rust systems.

For a scene with a moving actor, use [the collision panel](../../examples/game-editor/README.md#edit-collision-shapes)
to configure solid shapes, detection areas, probe exceptions and layers.
Inspect the overlay while playing, then [record a take](../../examples/game-editor/README.md#record-a-local-play-session).
The replay timeline follows actual fixed steps. A seek verifies the original
input until it reaches the selected step. **Record here** keeps that prefix
and accepts new controls. [Offline export](../../docs/game-readiness.md#export-a-replay-with-synchronized-audio)
can capture GPU images, per-step events and sound together.

For projects moving between engines, see
[Godot concepts in XRack](../../docs/game-development.md#find-a-familiar-godot-workflow).

## Separately built editor plugins

Build the [example](../../examples/game-editor/lift_plugin.rs) and explicitly
supply the trusted executable when opening a project.

```sh
bazel build --config=studio-local //:studio //examples/game-editor:lift_plugin
bin="$(bazel info bazel-bin)"
"$bin/crates/xrack-game-editor/xrack-studio" --project "$project" --editor-plugin "$bin/examples/game-editor/lift_plugin"
```

Select a spatial root, open **File → Extensions**, preview the command and
apply it. The example lifts the selection by 1.25 scene units. Undo reverts
the transaction. The [SDK](../xrack-game/src/studio/plugin_api.rs) depends on Serde and JSON.
Each command launches a new process so rebuilding the executable does not
require rebuilding Studio. A versioned JSON request contains up to 256
selected objects. Version 4 supplies world positions, optional local transforms,
the writable numeric and boolean fields available to the game data table and
the versions of attached authoring components.
Rebuild external plugins against the updated SDK. A reply may rename an object,
translate subtrees, set a local transform, change an exposed field, attach
or detach an authoring component, or transform a selection around a world pivot.
Use `Selection::read` for typed numeric values, `Selection::attach` for
validated initial scalar values and `Selection::detach` for a version-checked
removal. Required components are resolved by the host. Script source, the
scene transform and internal Studio components are protected from structural
changes. A dependency conflict rejects the entire batch. Use `serve_io` with
a recorded request to exercise the same protocol in a Rust test. Rotations use
pitch, yaw and roll in degrees. The host checks membership, finite transforms and scene validity
before publication. Messages are limited to 1 MiB and the synchronous
command has a three-second timeout.

The [tuning example](../../examples/game-editor/tune_plugin.rs) adds 25 hit points
to selected actors with `Attributes.health`, up to the reflected limit. Build
`//examples/game-editor:tune_plugin` and pass its executable to
`--editor-plugin`. Call `Selection::scalar` to inspect the canonical value
and bounds. `Selection::set` builds a `SetField` reply with the original value.
The host rejects stale, duplicate, unselected, protected and out-of-range
edits before publishing the transaction. Asset references, entity links,
script bodies and other strings stay out of the numeric field list.
Use `SetLocal` for transforms.

Only run trusted plugins. Process isolation does not sandbox file or network
access. The executable runs with the current user's permissions. No project
manifest authorizes a native executable.

## Shared runtime

- [xrack-game Play](../xrack-game/src/play/mod.rs) owns portable components,
  world setup, commands, the fixed step, physics, animation and checkpoints.
  See [a standalone scene](../../docs/game-development.md#run-an-authored-scene-without-studio).
- [The host session](src/play/mod.rs) adds project data, script bindings,
  hot reload, debugging and display adapters. Existing Rust imports of the
  shared components through `xrack_game_editor::play` still work.
- [logic](src/logic/) contains typed bindings, source projections, AST field
  access checks, signal dispatch and debugger capture. Only local tools
  decide how to render nodes or handle editing gestures.
- [assets.rs](src/assets.rs), [materials.rs](src/materials.rs), [motion.rs](src/motion/mod.rs)
  and [transfer.rs](src/transfer.rs) load declared inputs, validate materials
  and resolve edited or retargeted mesh clips.
- [simulation/mod.rs](src/simulation/mod.rs) adapts a session to a native host clock.
  Advance to an absolute duration, inspect the committed breakpoint and
  project poses by stable placement ID. Horizontal displacements and
  effective radii are in map pixels. Vertical displacements are in scene
  units. A host can supply health by placement. Otherwise actors receive
  ECS vitals or the default of 100.

To use this in another game, project its portable WorldMap, provide decoded
assets, call `Simulation::new` or `Simulation::with_health`, then consume
`poses()` on every successful `advance_to`. Keep a spawn-time mapping from
authored IDs to live entities. Each game controls its own binding semantics
and enabled systems. See the [Ironwood host](../../examples/ironwood/game_host.rs)
and the [wire contract](IPC.md#running-authored-scenes).

Run `bazel test --config=fast-ui //crates/xrack-game-editor:editor_test`
for clock, physics and actor binding checks.

## Live revisions

For an existing script change, `logic_only` and `reload_scripts` keep the
running ECS and physics host. For a layout, component or asset change,
`reconfigured` builds and validates a replacement. Publish it only after
the native game accepts its bindings. The source template and live component
values are separate. Existing runtime values are carried only where their
authored inputs still agree.

`checkpoint` pairs scene rows with actor outputs, pending ready events,
host health and debugger state. `restored` validates the authored source
before recreating the session. The native host must pair its own state at
the same boundary. See [Ironwood's trial history](../../examples/ironwood/trial.rs)
and [native bindings](../../examples/ironwood/bindings.rs).

## Native game modules

Choose a stable `GameModule::ID` and a numeric `VERSION`. Implement `GameModule::register` alongside `xrack_game::Plugin::build` on a
default-constructible module. Register reflected components, methods and
events in the former. Install resources and scheduled systems in the latter.
Build the same profile in the native host and the statically extended editor.

```rust
let profile = xrack_game_editor::GameProfile::new()?.with::<RotorModule>()?;
let simulation = xrack_game_editor::Simulation::with_profile(
    map, assets, true, Default::default(), profile,
)?;
```

The [sample module](../../examples/game-editor/samples/rotor.rs) depends on
the ECS and game app. The [editor launcher](../../examples/game-editor/hybrid.rs)
uses `xrack_game_editor::open_project_with_profile` and
`xrack_game_editor::check_project_with_profile`. For export, use
`xrack_game_editor::build_project_with_profile`. For file-backed actors the editor resolves
the current files into the map before passing it to a player. A runtime that
loads only a Tiled snapshot sees the source stored in that snapshot.

Each world installs a fresh plugin before actor initialization. Hot script
replacement keeps the world. Reconfiguration and checkpoint restoration
rebuild the schedule and preserve compatible reflected component state.
Opt in to persistent world resources with `GameModule::save_resources`. Registered state survives a session fork, live reconfiguration and the checkpoint round trip. Unregistered resources retain their plugin initialization behavior. See [versioned module state](../../docs/game-readiness.md#versioned-module-state).
A session owns its authoring profile. Use `session.profile()` to inspect its
module list. Create sessions with `profile.start`, `profile.load` or
`profile.restore`. The old constructors that accepted only an ECS registry
could lose module systems. A fork, runtime spawn, retirement or script reload
now reuses the session profile. Pass a prefab name to
`session.keep_spawn(&draft, id, Some(name))` or use `None` for an independent
placement. Private runtime components stay out of both forms.
Registering a native module does not enable remote access to its fields.
The host still controls its own remote object registry and protocol capabilities.

## Host-provided project examples

The desktop library creates an empty scene by default. Hosts can register a
static slice of `ProjectTemplate` values with `GameProfile::with_project_templates`.
Each template has a stable identifier and a trusted callback. The callback
writes into a fresh staging directory and populates the scene catalog and asset
database. Studio checks the resulting project before publishing it. Unknown
identifiers fail without creating a project. The registry survives native module
selection and document switches.

The [example host](../../examples/game-editor/projects.rs) supplies native callbacks
for Patrol and Arena. Those callbacks take priority over the shared starters.
The `desktop` library alone does not embed sample assets. The launcher registers
them with `GameProfile::with_project_starters`. The [default actor](src/logic/actor.xr)
is shared by the XRack source editor, the runtime and the AOT parity test.

## Opening a game project

Both launch modes share [manifest validation](src/game_project.rs).
`GameProject::level` checks a registered game and its map in the embedded
editor. `ProjectDocument::load` prepares an isolated player document that
may require additional protocol capabilities. It preserves the player's
scene bytes and resolves explicit workspace links. Use `save_copy` to
export a new project without replacing the source.

### Verify before exporting

Run `xrack-studio preflight --project PATH` for saved local Studio content. Add `--game-host HOST` for an independently compiled game, or `--target content` to verify a content directory without shipping a player. A successful dry run leaves no build output. The development Studio distribution can validate content. Use the AOT distribution for a bundled desktop player. See [release checks](../../docs/game-readiness.md#release-checks) for target selection, incremental installation, and JSON diagnostics.

### Building complete games

`GameProject::create_linked` writes the game levels, a public Studio projection
and shared actor source files in one staged directory. For gameplay use
`ProjectDocument::game_level` and load the returned bytes and assets together.
The standalone CLI takes the trusted host explicitly. The [Ironwood walkthrough](../../examples/ironwood/WORKFLOW.md)
covers opening, local multiplayer, Cook, installation and native export.

`cook_game` resolves sources for every declared level and calls the supplied
validator for each complete game scene. The snapshot contains the full level
data, including private host components. Only declared dependencies and workspace
metadata accompany it. `install_game` validates all restored levels in staging
before publishing the output directory. Keep the previous installed content
tree when installing a delta. An incremental Cook reads the previous **bundle**.

## Native scene synchronization

A fixed host calls `GameProfile::with::<M>()`. A multi-project host calls
`GameProfile::allow::<M>()` for each trusted module. The ordered module IDs
and versions in `scenes.json` select the active implementations. An unknown
ID or incompatible version fails before component decoding. No manifest field
can name an executable or dynamic library. The game host keeps control of its
own remote registration policy.

Implement `GameModule::generate` to provide a complete set of
[generated objects](../xrack-game/src/map/generated.rs) per managed scene.
Use `GeneratedObject::spatial(key, kind, local)?` to declare a native 3D
default in Rust. The generator can declare a child before its parent. An
editor override on one axis can coexist with new code defaults on another.
Use stable project-wide keys and optional parent keys. Returning `None`
means the generator does not manage that scene. An empty declaration
explicitly retires all objects in the generated set. Objects created by hand
are independent. Code-owned defaults live in the native scene settings.

`WorldMap::regenerate` stages a three-way merge using the previous native
defaults, current authored values and incoming definitions. New defaults
update unchanged fields. Resolve conflicts with `EditChoice`. The returned
plan exposes the resulting map and conflicting fields. Applying a stale plan
fails. Applying a valid revision to history takes a single undo step.
An edited object retained after its definition disappears becomes a manual
placement. Removing a referenced object requires repairing references first.
The game never needs to run a generator when loading an authored snapshot.

The desktop project APIs accept the same profile for check, export, Cook,
installation, replay and multiplayer. Cook resolves external scripts once
and hashes the same scene and script bytes it publishes. Unmodified assets
still stream from disk. A script-only change can therefore update both the
linked source and the inline copy in an incremental bundle.

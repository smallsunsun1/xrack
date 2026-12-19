# XRack game editor

XRack exposes two game packages. [xrack-game](../xrack-game/) owns world
data, the ECS application, native module declarations and scene reconciliation.
This package supplies the authored runtime, [IPC](IPC.md) and the optional
[Studio desktop library](src/desktop.rs). The [application](app/lib.rs)
and [independent game client](app/connected.rs) live here. Sample templates
and game-specific module registration live in
[examples/game-editor](../../examples/game-editor/).

## Run Studio

```sh
bazel run //:studio
bazel build //:studio
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
project="$HOME/FirstWorld.xrgame"
"$studio" --new "$project"
"$studio" --inspect-project "$project"
"$studio" --project "$project" --check 120
"$studio" --project "$project"
```

Choose a fresh folder for `--new`. The standalone distribution starts
with an empty level. Its binary is independent of sample assets and game
executables. On macOS, build a relocatable development app in a fresh output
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

## Shared runtime

- [play.rs](src/play.rs) defines the registered components, session, fixed-step
  schedule, physics, joints, animation, checkpointing and logic reloads.
- [logic](src/logic/) contains typed bindings, source projections, AST field
  access checks, signal dispatch and debugger capture. Only local tools
  decide how to render nodes or handle editing gestures.
- [assets.rs](src/assets.rs), [materials.rs](src/materials.rs), [motion.rs](src/motion.rs)
  and [transfer.rs](src/transfer.rs) load declared inputs, validate materials
  and resolve edited or retargeted mesh clips.
- [simulation.rs](src/simulation.rs) adapts a session to a native host clock.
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
Arbitrary plugin resources do not automatically become save-game data.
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

Patrol and Arena belong to the [example host](../../examples/game-editor/projects.rs).
Its CLI and project hub use the same registrations. A standalone engine consumer
does not link those maps or models. The [default actor](src/logic/actor.xr)
is shared by the XRack source editor, the runtime and the AOT parity test.

## Opening a game project

Both launch modes share [manifest validation](src/game_project.rs).
`GameProject::level` checks a registered game and its map in the embedded
editor. `ProjectDocument::load` prepares an isolated player document that
may require additional protocol capabilities. It preserves the player's
scene bytes and resolves explicit workspace links. Use `save_copy` to
export a new project without replacing the source.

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
Use stable project-wide keys and optional parent keys. Returning `None`
means the generator does not manage that scene. An empty declaration
explicitly retires all objects in the generated set. Objects created by hand
are independent. Code-owned defaults live in the Tiled scene metadata.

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

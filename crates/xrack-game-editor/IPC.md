# Studio player protocol

[Cargo players](../../docs/cargo-game.md) use the same protocol through the optional `xrack-game/studio` feature. The `checkpoint-handoff-v1` capability adds `DescribeModules`, `Checkpoint` and `ResumeCheckpoint`. Resume applies only to a fresh matching world and invalidates its old handles. A failed transfer leaves the previous game running.

The Studio executable can run a trusted, independently built player. The
player owns the game schema, simulation, input semantics and renderer. The
editor owns the window, draft lifetime, transport and generic controls. Rust
types never cross this boundary.

```sh
bazel build --config=fast-ui //examples/game-editor:editor //examples/ironwood:game_host
BIN="$(bazel info bazel-bin)"
"$BIN/examples/game-editor/editor" \
  --project "$PWD/examples/ironwood/samples/linked-project" \
  --game-host "$BIN/examples/ironwood/game_host"
```

Use an explicit, trusted executable. The game.json file cannot select a
program or set its command line. A child process can still access resources
available to the current user. Process isolation limits ordinary crashes and
ABI coupling. It does not sandbox malicious code or isolate a GPU reset.

## Cargo scene sessions

When both peers advertise `cargo-scenes-v1`, `OpenLevel` carries a manifest level ID and the draft bytes. The player reconciles registered Rust generators and returns the revised authored bytes only when they changed. `DescribeModules` reports the fixed step in nanoseconds, component versions, migrators and typed asset keys. The editor submits authored component changes and prefab operations against the current world handle. The host validates the complete proposed map before replacing the world.

The [shared frame producer](../xrack/src/engine/frames/mod.rs) is part of the optional Studio integration for native games. The editor owns process launch and the inherited frame store. The renderer draws the game's embedded view, copies it on the same GPU queue and acknowledges the slot after completion. The generic host leaves pose interpolation disabled. PNG sessions can defer GPU initialization until their first rendered frame.

## Staged frame transport

The optional `staged-rgba8-v1` capability selects a bounded file shared by two local processes. Windows uses a temporary path held for the session. Unix passes the file descriptor at process launch. Never send the path or texture identifiers in a scene. Each of the three slots reserves the maximum raster size. A successful frame contains no data payload. The reader uploads the selected slot with 256-byte row alignment and holds its lease through GPU completion. A reused visible frame avoids another upload. PNG is available when the peers do not negotiate native Metal or staging.

## Native Vulkan frame slots

The optional `vulkan-external-rgba8-v1` transport uses three dedicated device-local RGBA8 images with fixed 3840 × 2160 capacity. A resize changes only the active copy extent and local textures. Linux uses opaque memory descriptors passed via `SCM_RIGHTS` over the inherited Unix datagram endpoint. Windows uses named opaque NT handles scoped to the local session. The importer checks the adapter and driver UUIDs, slot, memory type and allocation size. Both sides must use the same physical device. This transport is for trusted local players only.

wgpu tracks the local texture layout. A separate HAL command buffer copies between it and the external image, with explicit Vulkan queue-family ownership transfers. Both peers wait for transfer completion. Native transport avoids CPU pixel readback. There is still a GPU copy at each end. Explicit native mode rejects unsupported devices.

## IPC 2 contract

The editor and game host must both speak IPC 2. Their build IDs are
diagnostic. The peer's protocol version, game ID, required capabilities and
scene schema are checked before the scene becomes editable. The two binaries
can be built independently. A mismatch requires a matching build.

- The handshake requires `simulation`, `objects`, `scene`, `authored-simulation`
  and `live-simulation`. At least one common frame transport is required.
- `object-edit` permits reflected patches and calls. A host may still restrict
  individual targets. Only a lossless scene can be edited and exported.
- `worldmap-workbench` requires editing. `lockstep-pair` requires `input`.
  Unknown required features fail closed.
- A failed edit leaves the last acknowledged draft available for reconnect.
  An active match is transient.

The independent game manifest uses a separate format number. A project
may name only the current fields, with no executable or command line.

```json
{
  "version": 1,
  "game": "ironwood",
  "entry": "Duskridge",
  "levels": ["Duskridge"],
  "scene_schema": 1,
  "requires": ["simulation", "input"]
}
```

The editor only opens a direct, regular `<level>.tmj` child of the selected
project. The manifest is limited to 16 KiB and each scene to 2 MiB.
**Save a copy** creates a new single-level project beside the source level.
The source map and its manifest are never overwritten. A matching player
supplies the serialized data. For the current self-contained Ironwood maps,
the game executable already includes the artwork. A linked workbench
copy additionally includes its portable Studio asset project. Each game
owns runtime asset resolution and component behavior.

## Wire format

Each message has two little-endian unsigned 32-bit lengths, a UTF-8 JSON
header (1 to 32 KiB) and an optional binary body. The default body limit
is 3,751,936 bytes. A negotiated high-density PNG response is bounded by
the requested RGBA8 frame size plus 64 KiB. This exception only applies
to a matching frame response. Scene and command limits stay unchanged.
The client sends one request at a time. The player starts with
`--studio-ipc`. Logs go to stderr. The portable channel uses stdin/stdout.

1. Exchange `hello` and `ready` with build, game ID, protocol version and
   capabilities. The editor verifies the selection independently.
2. Send `open` with the schema number and scene body. The player returns
   `opened` with a reflected view. Follow it with `outliner` for the tree.
3. Send `step` with a strictly increasing sequence, frame slot, 0 to 120
   fixed steps and at most 96 input events. A `rendered` reply echoes both
   identifiers and reports the new state. Preview input uses 1280 × 720
   logical coordinates. Ironwood advances at 20 Hz.
4. A successful scene edit returns the acknowledged draft. `restart` starts
   from that draft. `export` returns the serialized scene.
5. An `error` response rejects a request. On a broken channel, the editor
   ends the session. Reconnect starts a new process. The child also exits on
   EOF. No project executable is dynamically loaded into Studio.

## Remote objects

Use **Inspect pick** to jump to the primary game selection. Select an
object in the scene tree and choose a component in the inspector.
The host names the objects and components. Studio obtains field types, labels,
bounds, steps, read-only flags, choices and call signatures from the host.
Pause before editing. Boolean and enum buttons cycle values. Method inputs
accept positional values separated by commas. A vector occupies three
coordinates. For a vector followed by a boolean enter `1, 0, -2, true`.
The status bar shows
the most recent result or signal. Signal observation never executes code on
behalf of a remote client.

| Request | Reply | Meaning |
| --- | --- | --- |
| `inspect` | `inspector` | Replace the subscription with one component page, including its schema, typed values, revision, methods and signals. |
| `step` | `rendered` | Return a view and the original PNG or Metal frame. `change` can be absent, a value delta, a schema refresh or object removal. |
| `patch` | `updated` or `opened` | Commit one live component or return the validated replacement scene and a new world. |
| `invoke` | `updated` | Invoke one explicitly registered live method, returning its typed result and a fresh inspector. |
| `unsubscribe` | `unsubscribed` | Drop the active subscription and queued signals. |

Example headers use illustrative IDs. The first `world` comes from `opened.view`.
The component name and version come from the tree. Obtain `revision` from
the inspector or the last applied delta. Preserve 64-bit integers exactly.

```json
{"op":"outliner","world":17}
{"op":"inspect","target":{"world":17,"object":2,"component":"Status","version":1},"offset":0}
{"op":"patch","target":{"world":17,"object":2,"component":"Status","version":1},"revision":43,"edits":[{"op":"set","path":"stun","value":{"type":"uint","value":50}}]}
```

- Treat the world, object, registered component name and schema version as
  one address. Within it use canonical reflection paths such as `origin.x`,
  `route[2].x` and `speed.value`. Set `#[inspect(name = "...")]` for stability
  across Rust field renames. Labels, memory addresses, Rust type IDs and
  catalog offsets are unsuitable as identifiers. Opening, restarting and
  replacing a document invalidate every old target. A recycled entity slot
  receives a new remote ID.
- An inspector revision covers one page. A delta must match its target and
  base revision. On mismatch or schema change fetch a fresh inspector.
  On a catalog revision change, reload the tree and resolve by ID.
  The optional `focus` is a live object handle in the current world.
  At most 16 projected events per rendered frame are retained, with a
  `dropped` count. Each includes the originating fixed tick.
- The host checks a batch of 1–32 edits on the subscribed page. Values carry
  distinct tags for signed and unsigned integers, finite floats, booleans,
  text, choices, logical asset keys, authored entity references, option
  presence and list lengths. Text is bounded to 1024 bytes and paths to 256.
  List operations use `{"op":"insert","path":"route.len","index":0}`,
  `remove` with an index or `move` with `from` and `to`. The current UI exposes
  length and element editing. Ordered list operations are available to protocol
  clients. A failing edit leaves the live value or document unchanged.
- The host validates a document draft and opens it in a fresh simulation.
  Only this response replaces the editor's cached scene. Live patches and
  calls affect the running simulation only. Saving a copy exports the
  acknowledged document.

### Adding a game host

Use [xrack_game::studio](../xrack-game/src/studio/mod.rs) for framing and [objects](../xrack-game/src/studio/objects.rs) for
wire types. The player controls access through the [reflection adapter](../xrack-game/src/studio/reflect/mod.rs).
Build an explicit `xrack_ecs::Registry` for the remote session. Register
the components, methods and projected ECS events that may be exposed.
Use `#[inspect(read_only)]` or `#[inspect(skip)]` for sensitive fields.

1. Construct a new `Server` per world using the negotiated edit permission.
   Add authored `ComponentData` with `add_document`. Call `sync_structure`
   for stable labels and filters, or `sync` when these depend on changing data.
2. After each fixed step, call `observe` before the next event buffer rotation.
   Refresh membership before calling `view`. Direct inspect, patch,
   invoke and unsubscribe requests to that server.
3. On `Update::Draft`, validate and serialize a copy of the scene, then
   replace the player only after loading succeeds. On `Update::Live`,
   refresh the game's presentation and return the inspector. Registered
   methods must confine side effects to the detached receiver. Method and
   signal signatures use XRack ECS types (`i64`, `f64`, `bool`, `String`
   and finite `[f64; 3]`). A registered query reads the current receiver
   without changing its revision or consuming an undo entry. All calls
   use the same ownership and stale-selection checks.

The existing `text` tag carries method and signal strings. Use JSON string
quoting in the remote inspector for embedded commas or significant spaces,
for example `"Walk, North", true`. Text is limited to 1,024 UTF-8 bytes and
cannot contain a zero byte. An invalid argument or result rejects the call
before publication. Invalid signal payloads contribute to the dropped count.

See the [Ironwood host](../../examples/ironwood/game_host.rs) and its
[explicit registrations](../../examples/ironwood/battle.rs). The generic
editor has no dependency on Ironwood's component definitions.

## Scene authoring

The [scene wire types](../xrack-game/src/studio/scene.rs) describe a tree, placement operations,
viewport tools and a live history cursor. The editor still treats the
scene document as opaque bytes. The [WorldMap adapter](../xrack-game/src/studio/author.rs) lives
on the player side. It uses the same parent graph, integer transforms,
prefab operations and placement validation as the embedded editor.

### Editing

1. Start the player as above. A scene session opens paused. The **Scene**
   tree includes authored placements even if they have no registered component.
   The **Live** tree lists exposed runtime entities. Filter by name, type or
   ID. Click a row to select it, **+** to extend the selection or the check
   mark to remove a member. Fold a branch with its chevron.
2. Select children first, then the parent. **Parent to last** preserves world
   coordinates. **To root** detaches selected rows. The layout tool can move
   or duplicate subtrees, place palette entries, align, distribute, snap,
   turn by 90 degrees and scale spacing. Set X or Z moves the group by the
   displacement of its active point. The last selected row is the pivot.
   Translation counts a selected descendant only once. Rename uses one
   selection. Delete requires a second click and removes the entire branch.
   Detach linked prefab instances before deleting or duplicating members.
3. In Ironwood, **Center** moves the camera to an authored placement.
   **Pick / drag** selects or translates the nearest source object. Shift
   toggles membership. Drag a selected point to move the selection. **Place
   in view** uses the asset picker above. **Terrain** uses the game's brush
   list and a radius in half-units (1–16). A stroke is one transaction.
   **Game input** sends pointer events to the player. Running always routes
   input to the player. Game HUD contacts remain available while paused.
4. Multi-selection exposes only common registered component versions and
   shared field paths on the current page. An em dash means values differ.
   Editing a shared value commits one batch. Method calls and signal routing
   require a single entity. Step or resume to advance the simulation.

### Requests and validation

| Request | Acknowledgement | Behavior |
| --- | --- | --- |
| `outliner` | `tree` | A bounded JSON body contains authored rows, live handles, parent edges, palette and optional viewport tools. Refresh on world or catalog changes. |
| `author` | `authored` | Apply a typed operation to authored IDs in one draft. Return the replacement world, selection and scene body. |
| `gesture` | `picked` or `authored` | The player resolves logical coordinates against its projection, terrain, spawn identities and game rules. |
| `center` | `centered` | Move the camera without recording a scene edit. Optional projection points arrive with the next view. |
| `inspect_many` | `inspector` | Subscribe to the ordered, unique target list in one world and one scope. |
| `patch_many` | `updated` or `opened` | Recheck every member and revision. Stage all receivers or document components before publication. |
| `relink` | `traveled` | Reparent exposed live ECS entities against the current catalog. Verify the entire forest before committing any edge. |
| `restore` | `restored` | Load and validate a previous scene body against the current world. Echo the requested history point and return the replacement world. |
| `travel` | `traveled` | Undo or redo one live transaction against the current world and live cursor. |

An unchanged scene or parent assignment returns `unchanged`. A rejected or
unchanged operation preserves both history branches. One selection holds
up to 256 nodes. The wire encodes the world, registered component name and
version once per selection, followed by the ordered object IDs. The initial tree is limited to 8,192 rows and 2 MiB. The
32 KiB request header limit also applies to target lists. Hosts with larger
worlds should filter their exported set. The [reflection adapter](../xrack-game/src/studio/reflect/group.rs)
keeps individual page snapshots to detect stale edits even when two values
already differ.

### Spatial nodes

A spatial outliner row carries the authored parent-local TRS in `local`
and the resolved world XYZ in `position`. Both are absent on a point row.
The bounded `at` pin is for map displays. A spatial operation never reads
the pin to infer three-dimensional position.

The wire actions `create_spatial` and `set_local` accept a complete local
transform. `translate_spatial` and `duplicate_spatial` accept a three-number
world-space displacement. A selection containing both a parent and a child
moves the hierarchy once. The client can set horizontal coordinates with
signed decimal input. Hosts validate the operation against a draft before
returning a new world and selection. The same history boundary covers
spatial edits, map edits and component changes.

### History ownership

- **Scene** uses the editor's bounded XRack `History` with up to 32 undo
  steps. Each accepted snapshot includes the serialized document. The
  editor tracks selection by history point, sends the previous or next
  snapshot to the player, then moves the cursor only on acknowledgement.
  A failed load leaves the cursor and draft unchanged. A successful new
  edit after undo discards the redo branch. Saving a copy sets the clean
  point. A child process restart preserves this in-memory history while
  the editor remains open.
- **Live** uses up to 32 player-owned transactions containing native
  receiver snapshots or parent edges. A transaction can restore different
  original values for every selected member. A changed ECS revision,
  input to the simulation, a simulation step, a new world or a disconnect
  invalidates the live history. This history never enters the scene file.
- Use **Undo** and **Redo** in the active tab. With viewport keyboard focus,
  use Ctrl/Cmd+Z, Ctrl/Cmd+Shift+Z or Ctrl/Cmd+Y. Saving always exports only
  the acknowledged starting scene.

## Studio workbench and local peers

Choose **Workbench** or **Local duel** in the connected toolbar. To open
one directly, append `--surface workbench` or `--surface duel` to the
editor command. The default is `--surface scene`. A direct request for
an unsupported surface fails explicitly. In the normal scene view the
negotiated capabilities determine which buttons are available.

### Workbench transaction

1. `checkout` carries the current world and a copy flag. The game replies
   with `workspace`, the world, a mirrored-layout flag and one Tiled body.
   In Ironwood, the keep's `IronwoodRules` record stays with the game.
   Placement IDs survive the round trip. The host also supplies the palette
   in the outliner.
2. [The linked surface](app/connected/tools.rs)
   mounts the actual [Studio component](ui/studio.xr)
   in a dynamic child with its own scope and logical window geometry. It
   uses a temporary single-level project while the main player is paused.
   The content browser, import pipeline, animation and material graphs,
   physics, nested prefabs and the XRack visual logic editor all operate
   on this local project. **Play** inside this surface uses the standard
   Studio simulation and its XRack interpreter and debugger.
3. Stop local play, resolve the source buffer, then click **Apply to game**.
   Studio validates a self-contained project and sends just the projected
   scene with `publish`. The player checks the world and write capability,
   reads the schema losslessly, restores host-owned records by ID and
   class and validates a replacement simulation. Only `published` with
   its new world and acknowledged scene commits the operation. Rejection
   leaves the panel open. **Cancel** requires confirmation and drops the
   temporary project.
4. The editor attaches the portable project snapshot to the existing
   authoring history point. Undo and redo move scene and assets together.
   **Save** inside Studio stages work in the temporary project. Use
   **Save a copy** after applying to create a durable game project.
   The editor requests a fresh projection so later placement edits are
   reflected in the companion scene too.
5. A copy with `"workspace": 1` in `game.json` carries a `Studio/` directory
   with the current `scene.xrscene`, asset and scene manifests, dependencies,
   shared blueprint and material definitions, plus optional `debug.json`
   for breakpoint, watch and graph layout metadata. Window settings and
   executable plugins are excluded. Reopen the game project normally or
   open the companion directly with `editor --project path/to/Studio`.
   Each connected session projects one level. Multiple game levels can
   share one asset library and script directory. The 2 MiB budget applies
   per level. Use the complete project's Cook or export commands for a
   multi-level release. Save a copy creates a single-level draft.
   Asset files remain in the project on the editor side.

The workbench runs standard component previews and can start a trial in the game host.

### Two-process debugging

The editor leaves its original player paused and starts two additional
instances of the explicitly trusted host with the same acknowledged draft.
The west player reserves an ephemeral loopback listener with `listen`.
After `listening`, the editor submits `accept` and `join` before waiting
for either response. Each `joined` reply identifies its seat, simulation
tick and state digest. Both child processes use the existing game network
implementation. The editor does not implement game rules.

Each `peer_step` contains the common step count, frame sequence, a slot
for that seat and its own input batch. Both requests go out before the
first read. The editor checks sequence numbers, frame leases, matching
ticks and matching digests before presenting either `peer_frame`. The
two images have separate presenters. The game digest is a diagnostic
sample of game state. Matching samples cannot prove full determinism.

- Click a viewport to direct keyboard input there. Use **West**, **East**
  or **Split** for layout. Step and pause affect both players. Stop returns
  to the original draft. A lost seat or divergence ends the pair.
- In split view with sufficient vertical room, each seat shows host metrics
  and the last 60 update samples. Step time includes multiplayer sync.
  Render time includes the transport work in the game process. The bars
  show their sum, capped at 50 ms, with longer samples highlighted. These
  timings exclude editor composition and display presentation.
- `--surface duel --check 120` verifies a paired run. Use
  `--surface workbench --check 0` to inspect the authoring layout or a
  positive step count to check its local simulator.

## Running authored scenes

Choose **Workbench**, select an object and open **Blueprint**. Attach an
XRack actor or edit an existing one. Set a node breakpoint if needed.
**Run in game** checks the current source buffer and runs the unsaved
workspace in an isolated game world. Stop local Studio play before entering
a trial. The command is available only with a writable, compatible host.
To start a trial directly, pass `--surface trial`.

The two surfaces share [the same simulation library](README.md).
**Play** in Studio runs its generic fixed-step scene. **Run in game** binds
the scene to real game entities in a separate process. The script language
and visual graph use the existing XRack parser, compiler and interpreter.

| Message | Host behavior |
| --- | --- |
| `prepare_assets`, `asset_part` | Stage declared model and texture dependencies and optional breakpoint metadata. Acknowledge each packet with `stored`. |
| `trial` | Validate the projection and its world ID. Create a new game and retain the current player until `end_trial`. Reply with `trial_started`. |
| `step` | Send the normal image plus authoring clock, actor count, a sample pose and optional breakpoint location, arguments and locals. Stop the batch at the first hit. |
| `end_trial` | Restore the retained player, including its tick and selection. Reply with `trial_ended` and return to the same workbench. |

**Edit trial** pauses the game. Use **Update trial** to validate the updated
workspace against the current trial revision. Invalid edits preserve the running
world. **Stop** returns to Studio without publishing. Use **Apply to game**
and **Save a copy** to keep the changes.

The [resource transfer](src/ipc/pack.rs) uses a validated XRack asset manifest,
1 MiB parts, ordered offsets and a private per-transfer directory. The
limits are 2 MiB per scene or manifest, 4,096 declared asset inputs,
256 KiB of debugger metadata and 256 MiB of staged input bytes. Transfers
use manifest indexes. Absolute editor paths never enter the wire format.
Opening, applying, running a trial, reloading and restoring a history point
use their own asset versions.

Ironwood projects authored values on units matched at spawn. One fixed
50 ms game turn consumes alternating groups of two and three 20 ms
simulation ticks. Breakpoints pause after the committed simulation step,
before the next battle turn. Mirrored units share the west actor's script
output and west health reading. Game logic continues to own native orders,
combat and pathing. This integration covers ordinary connected play and
draft trials. The dedicated network seats use their existing lockstep
battle implementation.

## Live simulation

Select **Run in game** in the workbench. **Edit trial** pauses the active
world and returns to the same authoring surface. Edit an object, change its
components, add a mesh or adjust the hierarchy. **Update trial** validates
and submits the revision. The game stays paused until you step or resume.
A rejected revision leaves the last accepted game and its history intact.

- An edit to existing XRack source uses the running session directly.
  It keeps the physics world and actor handles. When the asset database,
  file sizes and modification times match the accepted imports, the editor
  can reuse that bundle and send only the scene and debug records. Use
  explicit reimport after replacing an asset outside Studio.
- For structural changes the player constructs a separate candidate world.
  It migrates compatible component state by stable placement ID and class.
  Motion state carries over when its layout, parent, terrain, pivot and
  motion inputs match. New script bindings receive their ready event on
  the next fixed step. Removed bindings lose their pose and collider
  overrides. Rebuilds regenerate physics contacts, schedules and handles.
- Ironwood accepts independent `actor` placements, imported OBJ/GLB/glTF
  classes and editable resource placements in addition to existing units.
  It checks the complete layout, including reserved anchors and footprints.
  Replacing required units, terrain, mission or ability definitions and
  moving fixed objectives requires a fresh trial.
- Paired game processes advance the authored session alongside the native
  battle. Each seat reports its simulation tick and pose digest in
  `peer_frame`. Both must agree before presentation. Breakpoint pauses and
  live editing are available in the separate single-player trial.

### Recording and keeping changes

The initial frame is captured automatically. **Snapshot** stores the
current state. **Record** captures subsequent fixed game turns, including
a stop at a script breakpoint. The arrow buttons and snapshot menu restore
the two worlds together. Each menu row shows a snapshot ID, game tick and
simulation tick. After seeking, advancing or issuing game input replaces
the later branch. Updating the trial starts a new history window. The
editor retains at most 48 moments with a 32 MiB budget for encoded ECS
state. Native battle snapshots have the same count limit and consume
additional memory. Recording is off by default. Snapshots are session-local.

Pause and select a placement. **Keep position** saves the western point,
including the movement of its descendants. **Keep pose** copies the
available orientation or scale into Appearance. The selected change enters
Studio's undo history after validation. Update the trial to try it again,
or stop and apply the workspace to keep it. Scripts may drive the same
fields again during play. Health, inventory, other runtime fields and the
original project files are excluded from writeback.

### Wire details

| Request | Reply | Semantics |
| --- | --- | --- |
| `reconfigure` | `trial_reloaded` | Check trial world and revision. `scene_len` identifies the scene bytes. With `reuse`, optional debug JSON follows. Otherwise upload the new bundle first. |
| `control` | `controlled` | A typed action selects an actor, toggles recording, saves a snapshot, seeks a point or requests an explicit property group for writeback. |
| `step` | `rendered` | The optional simulation controls report contains the current cursor, recording status, selection, retained moments and control revision. |

World IDs, control revisions and snapshot IDs have different lifetimes.
Never address a snapshot by the row index. The game rejects stale
revisions, discarded snapshots and attempts to control a regular scene.

## Presentation between simulation steps

A Metal peer may advertise `interpolated-frames`. Both endpoints must
negotiate it. During playback the editor sends the usual `step` request
with an optional `phase_micros` in the half-open interval [0, 50000).
This fraction selects a visual pose between fixed battle states.

The `present` request takes a sequence, a leased slot, the last acknowledged
battle tick and the same phase. It returns `presented` with that sequence,
slot and tick. It cannot carry orders or modify physics, actor clocks,
inspector revisions or recorded history. An out-of-date tick, a stale
sequence or an invalid slot is rejected. There is at most one request in
flight. Input, fixed simulation steps and editor commands take priority
over interpolation. The editor drops pending samples when pausing.
Single-step, breakpoints and snapshots display committed simulation poses.

The host submits the Metal blit before building the reflected view and
waits for that submission before allowing the slot to be read. The IO
worker posts completion through a weak UI reference. A heartbeat continues
to handle timeouts and idle requests. Neither endpoint waits for GPU work on
the editor UI thread. A host without this capability continues using `step`.

During trial play the editor retains the authoring component and its
session outside the active dynamic container. Returning to edit or
stopping the trial remounts that same component, including unsaved
changes and history. Only the foreground view participates in layout.
While a shared Metal session plays, an 8 ms heartbeat complements reply
notifications. Pose-only requests are spaced by at least one quarter
of a fixed simulation step. Input and authoritative steps retain priority.

## Native viewport density

`native-frame-size` is negotiated independently of the transfer method.
The editor uses the measured game rectangle and the window scale factor
to choose a physical size. It sends `raster` in `step`, `present` and
`peer_step`. Its integer value counts 16 × 9 pixel blocks per axis. The
valid range is 80 through 240. A value of 144 requests 2304 × 1296.
A missing field or an endpoint without this feature uses 1280 × 720.
The logical scene, mouse input, drag offsets, picking and selection
overlays all stay in the same 1280 × 720 coordinate system.

A size change schedules a fresh frame even when the game is paused.
A new density applies to the next available slot. Each lease retains
its own dimensions until all GPU reads finish. A Metal producer reserves
fixed offsets for three 4K frames before the first import, maps the
required page range per slot, and aligns each row to 256 bytes. An
existing mapping is never truncated on resize. The importer only rebuilds
texture bindings when the raster changes. The pipeline and sampler stay
live across resizes.

## Frame transport

- `--transport auto` prefers Metal on Apple silicon. The game and editor
  each wrap three page-aligned regions of a private inherited file in
  no-copy Metal buffers and linear RGBA8 textures. The child receives the
  anonymous file as stdin. Stdout carries a duplex Unix socket. A readiness
  reply follows a completed GPU blit from the player's render target.
  The editor samples the texture using CustomRender. The slot is reusable
  only after the visible frame and all submitted GPU reads release it.
- `--transport metal` requires the shared path. This is one GPU blit plus
  composition, with no CPU pixel readback in the normal shared path.
- `--transport png` requests GPU rendering with PNG readback and upload.
  Local frames use stored DEFLATE blocks without adaptive scanline filters,
  trading pipe bandwidth for shorter encode and decode times. Allow about
  3.7 MB per 1280 × 720 frame, or about 12 MB at 2304 × 1296. File
  exports keep their usual compression.
  Platforms without Metal use this route. The check command
  also reads back the final editor window to test actual composition.
- `--check 20` steps the game and composites an offscreen editor frame.
  An optional `XRACK_STUDIO_CAPTURE` path saves that frame at 2× by
  default. `XRACK_STUDIO_CAPTURE_SCALE` accepts a value from 1 to 2.5.
  The command prints the game raster separately from the editor image.
  Interactive windows always follow the active monitor.

## Verification

```sh
bazel test --config=fast-ui //crates/xrack-game-editor:editor_test \
  //examples/game-editor:connected_ui_test \
  //examples/game-editor:connection_test
```

The GPU suite launches a real player, exercises reflected objects and live deltas, verifies data preservation, terminates and reconnects a player,
and compares Metal and PNG viewport samples on Apple silicon. The static
editor and its richer scene authoring tools remain available from
[Ironwood Studio](../../examples/ironwood/README.md).

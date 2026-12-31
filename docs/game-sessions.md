# A game project from Studio to the player

See [Studio workflows](game-workflows.md) for stateful actors, scene tiles, shared animation graphs, asset recovery, field synchronization and browser releases.


A Studio project has one scene catalog, a database of logical assets and an optional [play.json](../templates/field-kit/play.json). The latter selects a project HUD, local players and which state travels with them. Use the existing XRack language and signal connections for game logic. The Rust host owns simulation, storage and external I/O.

For an installed project with a scripted encounter and three recorded trials, run the [Watchtower rehearsal](../examples/game-editor/acceptance/README.md).

## Start with the Field kit

Use **Field kit** in Studio's project hub or generate the same editable sample from the CLI.

```sh
bazel build --config=fast-ui //examples/game-editor:editor
editor="$(bazel info bazel-bin)/examples/game-editor/editor"
work="$(mktemp -d)"
project="$work/Field.xrgame"
"$editor" new "$project" --template field-kit
"$editor" --project "$project"
```

Press Play, enter the board, buy a blade for 10 of the 35 starting coins and equip it. Save and travel to the arena. The placement belongs to the new scene. The equipment and 25 remaining coins belong to the same player. Try the platform scene, go back and load a checkpoint. See the [controls and assets](../templates/field-kit/README.md) and [integration tests](../examples/game-editor/gameplay_test/campaign.rs).

## Edit play settings

Open the scene dropdown in the Studio toolbar. Choose **Play settings** in the project browser with Play stopped. Select a viewport layout, adjust the transition in 50 ms steps and enable a project HUD. The HUD button uses the configured source or `ui/hud.xr`. Continue editing that file with the language extension.

Choose a player and scene independently. The lower actor selector lists input-enabled placements and existing assignments. **Add player** creates a new seat bound to a free actor. **Assign** binds the selected seat to that actor for the selected scene. **Unassign** leaves a seat in its other scenes. Removing its final mapping removes the seat. Each seat has a stable ID, even when different scenes use different actor numbers.

Keyboard and touch each have one owner at a time. Assigning either to another player transfers that device. Several players can opt into gamepads. **Apply** validates the draft and replaces the project file atomically. **Cancel** leaves the file alone. When another editor replaces `play.json`, review its changes before applying a fresh draft. The UI and Rust hosts use the same schema. Keep custom IDs, portable components, shop rules, the save ID and global facts in `play.json`.

To capture the settings panel for review, use the same snapshot tool as for the scene.

```sh
"$editor" snapshot --project "$project" --scene 1 --view play-settings \
    --locale en-US --output "$work/settings.png"
```

## Author the interface

Place source, imports, translations, fonts and images under `ui/`. Set `"hud": "ui/hud.xr"` in `play.json`. Export an embeddable `GameHud` component. The host mounts it in the game's existing viewport. The root window, keyboard focus, GPU renderer and event loop remain host owned.

```xr
export component GameHud inherits Rectangle {
    in property <length> view-width: 720px;
    in property <length> view-height: 480px;
    in property <bool> paused;
    signal pause(active: bool);

    width <- root.view-width;
    height <- root.view-height;
    background: #00000000;
    toggle := Button {
        x: 12px; y: 12px; width: 100px; height: 36px;
        text <- root.paused ? "Resume" : "Pause";
        clicked => { root.pause.emit(!root.paused); }
    }
}
```

The [complete example](../examples/game-editor/samples/ui/hud.xr) uses Fluent translations. Preview the component with the XRack language extension. Play in Studio to receive live values. Projects ship their own source and resources. The AOT Studio and mobile shells mount a runtime-compiled HUD through `DynamicContainer`, so editing the project does not require rebuilding the player. The same fixture also runs in an independently compiled AOT test.

All recognized properties and signals are optional. The [interface contract](../crates/xrack-game-editor/src/interface/surface.rs) checks their types at load. Add private properties and functions for project-local presentation state.

| Inputs on GameHud | Type | Meaning |
| --- | --- | --- |
| `view-width`, `view-height` | length | Logical dimensions, including after device rotation |
| `level`, `notice` | string | Catalog scene name and latest command error |
| `loading`, `paused`, `can-back`, `has-skill` | bool | Travel, clock and available actions |
| `gold`, `health`, `max-health`, `mana`, `tick`, `players` | int | Live simulation values |
| `item-ids`, `item-counts`, `equipped` | [int] | Parallel inventory columns, equipped is 0 or 1 |
| `skill-keys`, `skill-cooldowns`, `skill-targets` | [string], [int], [int] | Parallel columns in slot order. Cooldowns use 50 Hz steps. A zero target means no current candidate. |
| `offer-keys`, `offer-ids`, `offer-prices`, `offer-currencies` | [string], [int], [int], [string] | Read-only shop catalog in project order. An unnamed item has an empty key. |
| `locomotion`, `grounded`, `move-speed`, `vertical-speed` | string, bool, float, float | Resolved [character motion](game-kits.md#read-the-same-motion-from-different-controllers) |
| `quest-stage`, `quest-count`, `quest-progress`, `quest-target` | int | Zero-based stage, stage count, current credit and goal |
| `quest-complete` | bool | All stages of a nonempty quest have completed |
| `fact-keys`, `setting-keys` | [string] | Keys for story facts and user settings |
| `fact-values`, `setting-values` | [int] | Values at matching indices |
| `dialogue`, `accept-text`, `decline-text` | string | Active dialogue and choices |

| Project signal | Effect |
| --- | --- |
| `navigate(level: string, push: bool)`, `back()` | Push or replace a named scene, or return to the previous one |
| `pause(active: bool)`, `save()`, `load()` | Control the session and the current level's slot |
| `buy(item: int)`, `equip(item: int, active: bool)` | Validate an offer or update the designated equipment slot |
| `choose(yes: bool)`, `cast()` | Resolve the current choice or cast the local actor's skill |
| `cast-slot(slot: int, target: int)` | Cast the zero-based slot. Target 0 requests automatic selection. A positive value is a scene placement ID. |
| `input(name: string, down: bool)` | Submit a named input action |
| `setting(key: string, value: int)` | Update a persistent integer setting |
| `bind-key(player: string, name: string, key: string)` | Rebind a named action of the selected local player |

The default skill bar shows up to eight abilities. Use keys **1–8** or press a slot. A project HUD can issue the same command through `cast-slot`. The host resolves the local player, honors an explicit or authored target, and defaults healing and buffs to the caster. For untargeted damage it picks the nearest living opponent in range with a clear path. Placement ID breaks ties. Two actors without faction data can duel. A successful request still needs to pass the simulation's resource, tag and timing checks on release.

When upgrading a save, a named skill keeps its remaining cooldown even if it moves between primary and secondary slots. A newly equipped skill starts ready. An interrupted attack does not resume in the new slot.

Rust hosts can use `session.issue(GameplayCommand::Slot { actor: 1, slot: 1, target: 3 })`. The same gate handles movement, group notifications, motion requests, purchases, equipment and dialogue. Live commands are refused during replay. Only accepted requests enter the tape. Script and AI decisions run again on the fixed clock. All cast sources enter the same windup, contact and release logic. Recording internal decisions as additional external requests would execute them twice.

Studio watches linked sources. A bad HUD edit leaves the last working component mounted. A valid replacement receives current world state and starts fresh local widget state. Stop Play before changing gameplay settings. Source metadata and debugger history stay outside the game save.

## Carry state and assign devices

Give each seat a stable string `id` and an `actors` map from scene names to local placement IDs. A menu may omit every placement. The inventory owner in one scene can have a different ID in the next. Use `globals` to name facts that should survive transitions, including currency, dialogue flags and objective counters. The other facts remain local.

A player may declare `carry` for registered, portable component data. The standard host permits `Inventory` and `QuestLog`. Use `GameProfile::allow_carry` to opt another reflected component into this policy. Scene-local entity references cannot travel in portable data. Enable `carry_vitals` only when the actor has combat attributes in every participating scene. Restoration clamps health and mana to the destination limits.

Set `keyboard` or `touch` on at most one player per device type. Multiple gamepad seats are allowed. An unassigned controller claims a free compatible seat. Disconnecting releases that seat. Explicit hosts can use `join_player` and `leave_player`. Physical device handles never go to disk. Key bindings follow the seat when another scene offers the same action.

Choose `shared`, `auto`, `horizontal` or `vertical` in `views`. A split viewport has its own camera and pointer projection. Stable seat order determines tile order. Four seats share one simulation and one set of assets. In the portable player, all camera neighborhoods participate in the cell budget before forecast cells. Prefetched geometry is invisible until an observer reaches it.

The scene stack validates the destination before committing. Studio retains the last local checkpoint of each visited level in memory until Play stops. Returning to that level restores its clock and actors, then applies the latest portable player state. The portable player starts a background preload while fading out. The old session stays active on a failed handoff. Set `fade_ms` to zero for a direct transition. Pausing preserves the current sub-frame pose. Stepping advances the committed tick.

Use a stable `save_id` for an installed desktop game that can move between directories. Without it, saves are scoped to the installation path. Installed players keep progress outside their read-only content tree. Studio's local Play saves remain beside the source scene.

## Inspect and reproduce

```sh
"$editor" debug-actor --project "$project" --scene 2 --actor 1 --ticks 90 \
    --output "$work/actor.jsonl"
"$editor" snapshot --project "$project" --scene 2 --ticks 30 \
    --scale 2 --output "$work/board.png"
"$editor" preflight --project "$project" --target desktop --ticks 120 \
    --render --export "$work/desktop"
```

Use `--stop-line N` to stop at an executable actor source line. Add up to three `--watch Component.field` values. Use `--when-changed Component.field` with a watched numeric or boolean field to filter hits. To reconstruct input, pass `--replay FILE` and select a tick range within that recording. JSON Lines output includes event arguments, source locations, callers, locals, reflected reads and writes and the actual signal outputs.

The interpreter program cache uses exact source identity, bounded entry count and a source-byte limit. Host bindings and debugger hooks are session-specific. The preflight replay report records how many distinct actor programs were prepared or reused. Program compile time excludes binding, game system execution and GPU work.

In the Studio profiler, select a frame and open Timeline or ECS storage. Worker bars use the actual execution times. Export writes `timeline.json` for a trace viewer, `systems.folded` with nanosecond weights, component and event CSV files and separate CPU, GPU and display measurements. ECS storage includes sparse indexes and inline data. Heap allocations owned by component fields, allocator overhead and GPU allocations have separate lifetimes and are excluded from that total.

## Move inputs and share asset packs

```sh
"$editor" asset-paths --project "$project"
printf '%s\n' '[{"from":"assets/prism.gltf","to":"models/prism.gltf"}]' >"$work/moves.json"
"$editor" asset-paths --project "$project" --plan "$work/moves.json"
"$editor" asset-paths --project "$project" --plan "$work/moves.json" --apply
"$editor" pack-assets --project "$project" --keys beacon.obj,prism.gltf --output "$work/pack"
"$editor" new "$work/Other.xrgame" --template empty
"$editor" import-assets --project "$work/Other.xrgame" --pack "$work/pack" --namespace kit --apply
```

Moves accept directories as well as individual project-relative files. Only declared inputs move. Add `"relink": true` when the files already moved. Re-import must resolve every sidecar, so move relative dependencies together. The manifest is replaced after validation. An existing destination, conflicting key or invalid dependency aborts the publication. File moves use hard links on a single file system. A failure to retire an old filename after publication appears under `retained`.

Packs carry data and a dependency manifest. Import without `--apply` to inspect the change. A namespace adds a prefix to logical keys, leaving the texture and sound suffixes intact. The pack contains no editor history, plugin commands or destination-project changes.

Asset moves and imports use the same manifest lock. If another writer is publishing, retry after it has finished and preview the new plan. Relocation rechecks the staged inputs and the manifest before publication. Check `retained` before removing an old name when a second application is also editing those assets.

## Reuse a native desktop player

Build an AOT player kit on each supported desktop. Keep these kits in a trusted artifact store. A content workstation can validate Studio projects and assemble a Windows, Linux or macOS directory from the corresponding kit.

On Windows the Bazel Studio launcher declares its linked allocator runtime. Direct desktop exports, installed builds and player kits include `mimalloc-override.dll`, the matching redirection DLL and `mimalloc.txt`. Move the whole output directory, including `content.xrgame`. A different Cargo player keeps its own dependency set. The exporter does not copy arbitrary DLLs from the host or project directory.

The quick Studio launcher also publishes the exact AOT literal table it loaded, under `studio-values.json`. A relocated player opens that adjacent file without Bazel runfiles. Rebuild the kit after changing the host or its UI table.

Pass `--library` for each additional file required by a custom player kit. Do not list a runtime file already declared by the launcher. The kit reports its packaged libraries and notices.

```sh
"$editor" player-kit --output "$work/mac-runtime"
"$editor" assemble-player --project "$project" --kit "$work/mac-runtime" \
    --target macos --arch aarch64 --ticks 120 --output "$work/field-player"
"$work/field-player/xrack-player" --check 120
```

Assembly validates the kit metadata, declared files, engine release and native module requirements. The report identifies the content-checking host. The destination binary stays unexecuted during assembly. Launch and test it on the matching system. The content fingerprint detects changes but does not authenticate a distributor. Code signing, installation and store submission remain platform-specific. For Android and iOS use the [mobile project workflow](game-readiness.md#studio-mobile-player).

To prepare a macOS application, pass `--bundle-id` and choose a new `.app` path. The application loads `Contents/Resources/content.xrgame` relative to its executable. The last three commands below sign and verify a local development build on a Mac and run the bundled player headlessly.

```sh
app="$work/XRack Field.app"
"$editor" assemble-player --project "$project" --kit "$work/mac-runtime" \
    --target macos --arch aarch64 --bundle-id dev.xrack.field-kit \
    --ticks 120 --output "$app"
codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"
"$app/Contents/MacOS/xrack-player" --check 120
```

## Load, stage and retire a scene

`Game::request_scene()` creates a unique request. Keep its `status()`
to observe this mount across threads. `request.prepare(|| game.load(root,
level))?` validates the map and installs components, resources and systems.
It returns a `PreparedGame` in the ready phase. Only `activate()` exposes
a running game. Drop a pending or staged load to cancel without replacing
the current game. `Game::start` performs both operations immediately.
Pausing preserves the world, scene identity and first-frame state.

The native game window and connected viewport acknowledge a successful
frame submission. A custom host calls `status.acknowledge_frame()` after
its first successful draw. Headless logic can be active without a frame.
`interactive()` requires an active scene and an acknowledged frame. This
is separate from the actor `Ready` event and from display presentation
timestamps. A receipt for a disposed mount cannot activate a later one.

## Shared asset ownership

The streamed player uses typed `AssetServer` level keys. Inspect
`PlayerProject::asset_status(index)` for pending, ready, stale and failed
loads, including the diagnostic string. Retrying a failed preload uses
the current content. A project shares decoded meshes, sounds and images
across overlapping levels using the input files and their content stamps.
Live levels hold strong leases. Inactive cache entries own weak references.

`AssetDatabase::dependency_order` resolves indirect dependencies first.
`invalidate_many` expires all reachable revisions once. A stable
`AssetKey<T>` resolves to the current `AssetHandle<T>` on the issuing
server. Held values can outlive an invalidated handle. Use `load_now`
for synchronous imports, `request` for direct jobs and `enqueue` for
priority-based work. Call `poll` to dispatch queued jobs and collect
completions. The queue accepts 256 entries. Higher priorities go first,
with arrival order breaking ties. Expired scene tokens and superseded
versions cannot publish into a new mount. Two scenes requesting the
same key share a successful load. If the first scene goes away, the
second keeps its own loader until the old worker releases the reservation.

### React to import results

Subscribe before starting an import and keep the reader alive. Poll on the
owning thread to commit asynchronous jobs. Each reader sees future events
independently. Cache hits, cancelled workers and superseded imports do not
emit a second completion.

```rust
use xrack::assets::AssetEvent;

let mut changes = assets.subscribe();
// Request imports and keep the scene scope alive across updates.
assets.poll();
for event in changes.by_ref() {
    match event {
        AssetEvent::Ready(handle) => attach(assets.get(&handle)),
        AssetEvent::ReadyWithDependencies(handle) => publish_graph(handle),
        AssetEvent::GpuReleased(handle) => retire_gpu_record(handle),
        AssetEvent::GpuRetired { handle, residency, outcome } =>
            record_completion(handle, residency, outcome),
        AssetEvent::Invalidated(new_revision) => schedule_reload(new_revision),
        AssetEvent::Failed(handle, message) => report(handle.key(), message),
        AssetEvent::Resync => reconcile_visible_assets(&mut assets),
    }
}
```

An invalidation carries the new revision. One call to
`AssetServer::invalidate_many` issues a single event per affected key
including indirect dependencies. Readers share the most recent 256 events.
A reader that falls behind receives `Resync` and resumes at the live
position. A handle identifies an import and does not keep its bytes alive.
When the last reader drops, the event history is released.

### Development reload and renderer lifetime

`AssetServer::load_graph` imports dependencies in topological order, then
publishes `ReadyWithDependencies`. The loader receives the source and
previously imported values indexed by logical key. Keep the returned
`AssetGraph` to pin the imports together. The graph and its root must fit
the configured cache budget.

```rust
let live = assets.watch(&key, |source, _dependencies| {
    let bytes = std::fs::read(&source.file)?;
    let size = bytes.len().max(1);
    Ok((bytes, size))
})?;
assets.poll();
let current = live.snapshot();
```

Only explicitly watched graphs participate. `poll` checks local file
contents on the caller at most four times per second. `poll_files` forces
one check. A failed update keeps the last complete graph available for
drawing. Reserve enough capacity for the old and new graphs to overlap.
For large assets use explicit invalidation and workers outside the render
loop. Dropping the last live subscription stops future checks for that graph.

Obtain a token with `assets.gpu_lease(current.handle())`. Attach it after
registration with `render.keep_resident(key, token)`. The final clone's drop
sends one `GpuReleased` event per residency period. This tracks ownership
of the renderer registration. The graphics driver can retire physical
allocations later, after submitted commands finish.

### GPU queue completion

`GpuReleased` fires when the last lease drops. A second event,
`GpuRetired`, reports the outcome of the submitted work tracked for
that residency. Record `lease.residency()` before handing the lease to
the renderer. A new lease for the same revision can coexist with an old
submission still in flight. The two periods have different IDs.

`GameRuntime::frame` registers a queue callback for active leased batches
after calling the host's submit closure, including a partial submission
followed by an error. A custom host calls
`render.track_submission(&renderer)` after the last submission. For
another backend, hold a ticket from `lease.track_submission()` and call
`ticket.complete()` from its completion callback. Only the ticket crosses
threads. Dropping an outstanding ticket records `GpuOutcome::Abandoned`.

Keep the device or event loop progressing so the queue can deliver its
callbacks. Call `assets.poll_gpu()` or `assets.poll()` on the owner thread.
The server reports `GpuOutcome::Completed` only after every tracked callback
has completed and the last owner has released the lease. An unused lease
only emits `GpuReleased`. These events do not measure physical memory
reclamation or presentation time.

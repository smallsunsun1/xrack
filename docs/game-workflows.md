# From a Studio scene to a playable build

For a project with its own Rust binary, follow the [Cargo game workflow](cargo-game.md).

Use this guide with the existing Field Kit. It has a project-owned HUD, a top-down board, an arena and a platform scene. [Game sessions](game-sessions.md) describes controls, player seats and checkpoints. All the examples here use Studio's native scene format, Rust ECS components and ordinary XRack source.

```sh
bazel build --config=fast-ui //:studio //crates/xrack-compiler:xrackc
bin="$(bazel info bazel-bin)"
studio="$bin/crates/xrack-game-editor/xrack-studio"
work="$(mktemp -d)"
game="$work/Field.xrgame"
"$studio" new "$game" --template field-kit
"$studio" --project "$game" --check 60
```

## Share code and isolate state

Actor input snapshots reuse a decoded field while its exact ECS component row is unchanged. Linked reads also check the link's revision and the current placement mapping. Writing a different entity's component does not invalidate that input. Mutable access to the same component counts as a write. Event delivery, callback receivers and staged mutations stay local to each evaluation. The cache is discarded with the actor host and is never serialized.

Select the gate in the board scene, open **Blueprint**, and inspect its linked file. A portable actor exports one `ActorLogic inherits Object` with a public `tick(frame: int, hp: int)`. Add output signals only when needed. An input configures an instance. An in-out property or private stored property can change across ticks. Locals last for one invocation.

```xr
export component ActorLogic inherits Object {
    in property <int> stride: 1;
    private property <int> visits: 0;
    signal pose(yaw: int, scale: int);

    public function tick(frame: int, hp: int) {
        for step in [1, 2] {
            root.visits += root.stride * step;
        }
        root.pose.emit(root.visits, 100);
    }
}
```

Attach **ActorInputs** to two actors that use the same script. Add a row with name `stride` and value `2` to just one of them. The bindings share the compiled program. Each entity has its own values and last outputs. Checkpoints capture those values, including private stored fields. Reload transfers compatible values by name and type. A recycled object starts with fresh defaults. Actor inputs accept integer, float, boolean, short string and vector3d values. Use JSON triples for vectors. Private properties stay outside the inspector input contract. Put state that other systems or the network must inspect into a registered ECS component.

The visual editor can modify a bounded subset of statements. If a valid actor uses a feature outside that subset, Studio keeps the original text and offers a read-only view with source locations. You can still edit the source, run Play and inspect interpreter stops. The graph limit of 128 nodes and eight nested statement levels applies to visual editing. The [actor host](../crates/xrack-game-editor/src/logic/script.rs) separately enforces a 32 KiB source limit, up to 48 stored scalar properties, a bounded work estimate and up to 256 distinct scripts per scene. Loops use an integer literal from 0 to 256, a literal array or an immutable local initialized from a literal array of at most 256 elements. Nested loops and local function calls count toward the same budget. Recursive helpers, dynamic component paths, unregistered host methods, unresolved imports and resource URLs are rejected for portable actors. Use [build-kit](game-kits.md) to resolve pure helper modules before installation. A project HUD can use its declared UI imports.

```sh
"$studio" debug-actor --project "$game" --scene 2 --actor 3 --ticks 60 \
  --watch Appearance.yaw --output "$work/gate.jsonl"
```

The [stateful actor fixture](../examples/game-editor/samples/stateful.xr) exercises the same signal and field behavior with the compiler, interpreter, Rust AOT and Play.

### Edit actor properties in Blueprint

Open **Component API → Fields → Variables** on an attached actor. Enter a name, scalar type, visibility and optional initial expression. **Save property** writes a normal XRack declaration. Choose **Edit** to change a default. **Load** creates a local at the selected execution pin. **Write** inserts an assignment that you can edit in the expression panel. The editor checks all linked instances before committing the source. An input is read-only in actor code. Change its per-instance starting value in **ActorInputs**.

The palette shows the committed value during Play. The private storage stays on that actor. Changing an existing type or visibility requires a source edit. Records, loops and other constructs outside the editable subset still run when they pass the actor contract and the compiler. Studio preserves their original source.

### Notify a group

Open **Groups** at the bottom of the scene outliner. Select a group, or enter a new name and add the current selection. Toggle individual rows, filter to members, or select all members in the outliner. Every multi-object membership change is one undo step. Removing a name leaves the component on the actor so its declared callbacks remain available.

Use **Project groups** to see names across every open scene, including unsaved levels. This directory also lists local names that have no declaration. Select a name, add a description and choose **Declare group**. Now every scene lists the group, even with zero members. Open a level from its row to edit local membership. **Remove declaration** only removes the shared name and description. The group directory has its own undo and redo history. Save the project to persist the declarations.

The optional `groups` object in `scenes.json` maps names to single-line descriptions. Use up to 512 names of at most 96 bytes each, with descriptions of at most 256 bytes. This metadata ships in the project catalog. Runtime delivery stays within the running scene. A project declaration alone never causes a subscription.

Field Kit's Arena already contains a group named `crew`. Select an actor and open **Groups** during Play to see the live roster. Enter state ID 3 as the notification value and click **Send message**. The first member sends the value at the next step. Use **Reverse** for child-first notification. The example's [shared actor](../templates/field-kit/crew.xr) starts a timer when the animation arrives and releases playback when it expires.

Attach **Groups** to the sender and each receiver. Enter names in the inspector or use `join-group(name: string) -> bool`, `leave-group(name: string) -> bool` and `in-group(name: string) -> bool`. Names match exactly. For example, `crew.red` and `crew` are different groups. Local changes are immediately visible to `in-group`. The next simulation boundary refreshes `group-size(name: string) -> int` and `first-in-group(name: string) -> int`. The first ID is zero for an empty group.

The [group and motion actor](../examples/game-editor/samples/group-motion.xr) is a complete script. To try it, attach **XRack**, **Groups** and **MotionPlayback** to two actors in an existing scene. Use the same source for both actors. On the first tick each joins the crew and requests one message. The first request wins and both actors travel to state 4 on their own graphs.

```xr
export component ActorLogic inherits Object {
    private property <int> visits: 0;
    callback join-group(name: string) -> bool;
    callback notify-group-unique(name: string, value: int);
    signal group-message(name: string, value: int);
    signal pose(yaw: int, scale: int);

    public function tick(frame: int, hp: int) {
        if frame == 0 {
            let added = root.join-group("crew");
            if added { root.notify-group-unique("crew", 15); }
        }
    }

    on root.group-message(name, value) => {
        if name == "crew" {
            root.visits += 1;
            root.pose.emit(root.visits * value, 100);
        }
    }
}
```

Declarations may be grouped at the top of the component. Each subscribed host signal needs one matching `on root` handler. Groups deliver after the normal tick and ordinary handlers. Messages sent by a handler wait for the next step, including across save and restore. A recycled sender loses its pending work. The engine looks up recipients when draining the queue.

| Callback with arguments `name: string, value: int` | Order |
| --- | --- |
| `notify-group` | Parent before children, in scene order |
| `notify-group-reverse` | Reverse of scene order |
| `notify-group-unique` | First unique request per group and step |
| `notify-group-unique-reverse` | Same deduplication with reversed recipients |

The queue holds 32 requests per sender. The total request and delivery limits are each 8,192 per drain. A rejected drain publishes no partial group notifications. An actor host also limits ordered deliveries after expanding subscriptions. Keep per-tick fan-out bounded.

Rust hosts can use `Session::notify_group` and `Session::group_members` with placement IDs. For a custom simulation, rebuild [GroupIndex](../crates/xrack-game/src/groups.rs) in scene order and call `dispatch` once per step before invoking actors. `GroupIndex::call` invokes a registered method or query on the group, skipping missing receivers. `GroupIndex::set` applies one reflected field edit to all members. Failed calls or writes discard the staged batch. Register custom ordered ECS events with `Registry::register_ordered_event`.

## Spawn and paint a hierarchy

Capture the gate, its sensor and indicator as a single rooted prefab. During Play, **Spawn copy** duplicates all children of the selected root. **Recycle** on that root retires its subtree. **Keep prefab and stop** can promote the complete copy into a draft. The runtime registers fresh identities and reconnects references between members, including forward references. A failed body or joint leaves the original world unchanged. A save taken immediately after creation retains any pending activation events.

Rust hosts can call `Session::spawn_tree_at(prototype, [x, y])` with map coordinates. To give an actor the same control, add **TreeSpawner** to a separate switch, set its prototype to the authored gate root and attach the following script.

```xr
export component ActorLogic inherits Object {
    callback spawn-tree(x: int, y: int);
    callback recycle-tree();

    public function tick(frame: int, hp: int) {
        if frame == 1 { root.spawn-tree(200, 100); }
        if frame == 101 { root.recycle-tree(); }
    }
}
```

The switch can own several trees. Queue up to 64 commands per tick. Each request is applied after actor evaluation in placement order. The pool budget counts all copied entities. Nested spawners can reference external authored prototypes. Retire their summons and remove external references before recycling. See [the Wave example](game-kits.md#spawn-and-retire-safely).

In **2D Layout → Tiles**, select **Scene tiles** to cycle through single-root 2D prefabs. Use the paint, box or fill tool. Each gesture places at most 128 instances in one undo transaction. Clicking an already painted matching cell keeps the same IDs. The eraser targets painted instances and protects ordinary placements. Collision and navigation queries use the placed components. Use **Layers** for decorative atlas cells.

## Move scenes and recover asset references

The project browser's **Files** control operates on the current saved level. Enter a project-relative path such as `chapters/forest.xrscene` or move the level earlier or later. Resolve external changes and save all drafts first. File operations are published to disk. Reverse a move by entering the previous path.

The IDs in `scenes.json` remain stable across moves. The catalog holds up to 1,024 unique IDs. The optional `paths` map overrides default filenames. Game settings, travel, replay names and save slots refer to the IDs. Close Studio before applying a CLI plan. Always review its dry run.

```sh
"$studio" scene-files --project "$game"
cat > "$work/order.json" <<'JSON'
{
  "paths": { "board": "chapters/forest.xrscene" },
  "order": ["scene", "board", "arena", "platform"],
  "entry": "scene"
}
JSON
"$studio" scene-files --project "$game" --plan "$work/order.json"
"$studio" scene-files --project "$game" --plan "$work/order.json" --apply
```

Destination paths must be distinct portable relative names. The transaction rejects overwrites, path traversal, symlinks and stale catalog writes. Move authored levels before producing streamed archives.

New projects and saved imports record source fingerprints. For an existing project with all inputs present, run `asset-paths --project "$game" --index`. Use `--references` to include a `scene_references` table keyed by asset and scene ID. These counts include typed fields, implicit model bindings and unplaced prefab parts. They remain available while a source is missing. After an external move, inspect `asset-paths --project "$game"`. Each missing row lists matching candidates. Only unique matches appear in `suggested`. Save the reviewed array as a plan, then use the [asset move commands](game-sessions.md#move-inputs-and-share-asset-packs). Rebuilding the index requires the original inputs, so index before moving files.

### Import an animated model

Select a trusted Blender executable explicitly. Studio runs it on the asset worker, with automatic script execution disabled. A complete GLB must pass import validation before the candidate replaces a logical model key.

```sh
"$studio" --project "$game" --blender "$blender"
"$studio" import-model --project "$game" --source "$source_fbx" \
  --key hero.glb --blender "$blender"
"$studio" import-model --project "$game" --source "$source_blend" \
  --key hero.glb --blender "$blender" --replace
```

The project stores the converted mesh. Keep the authoring source and repeat the command for future revisions. The executable runs as the current user. Use trusted files and tools. Converter errors, missing dependencies and incompatible animation mappings stop publication.

## Reuse an animation state machine

In the Field Kit arena, select object 1 and open **Animation**. Use **Link library** to choose [hero.xrmotion](../examples/game-editor/samples/hero.xrmotion). The sample binds the five clips on `prism.gltf` and groups movement and reaction states separately. Try **Animation regions** to inspect each group.

**Save library** writes a new `.xrmotion` asset. **Link library** installs it for the selection and refreshes existing users of its key in that scene. **Make local** detaches the selected graphs and preserves their resolved values. Refreshing a library preserves per-state clip, pose, loop and position overrides. Undo the transaction to restore every affected actor.

Open **Animation regions** with Play stopped. Pick a parent on the left and select its direct states in the middle. The first selected state becomes the entry. Name the group and choose **Create region**. A new local library starts with the selected actor's current graph if it has no link. **Save region** exports only the highlighted branch. **Replace region** checks a saved branch before applying it to the library and its linked actors in the current scene. A star beside a clip marks an override on the selected actor. The animation panel shows resolved clips and opens the matching node when that pose has exactly one state. Keep stable state IDs wherever the parent targets individual states. Imports leave a conflicting document untouched. **Undo** restores the prior region and affected actors together.

```json
{
  "version": 1,
  "key": "Hero",
  "root": "main",
  "regions": {
    "main": {
      "entry": 1,
      "children": ["movement"],
      "states": [{"id": 3, "pose": "cast", "clip": "Cast", "repeat": false, "position": [500, 60]}],
      "links": [
        {"from": "movement", "to": 3, "guard": {"on":"cast"}, "blend": 4},
        {"from": 3, "to": "movement", "guard": {"after":20}, "blend": 3}
      ]
    },
    "movement": {
      "entry": 1,
      "states": [
        {"id": 1, "pose": "idle", "clip": "Idle", "repeat": true, "position": [20, 60]},
        {"id": 2, "pose": "travel", "clip": "Travel", "repeat": true, "position": [260, 60]}
      ],
      "links": [{"from":1,"to":2},{"from":2,"to":1}]
    }
  }
}
```

A transition to a region enters its entry state. A transition from a region applies to each of its descendant states. At equal priority, child links come before parent links. The same state may receive transitions from several regions, but each region can have only one parent. Keep IDs unique within the library and maintain them across versions. Compilation validates the flattened graph, including a maximum of 256 states and 1,024 directed links across up to 256 regions. Rust tools can use [MotionSet](../crates/xrack-game/src/graph/motion.rs) to group states, extract a self-contained branch with `branch(name)` and graft it into another library with `replace_branch(name, replacement)`. Runtime animation sampling, marker delivery, saves and debugging use the regular MotionGraph.

The import checks every linked clip on the receiving model, including retargeted clips. If the source no longer has an overridden state or would orphan a cue or blend, Studio keeps the existing graph. Detach the affected actor before changing its transitions independently.

### Choose transitions

Select a state, open **Transition**, then select an outgoing link. Choose its mode and priority. **Earlier** and **Later** change source order for tie breaks. The inspector accepts a priority from 1 to 999. The default is 1. Existing links use automatic selection by default.

| Mode in Studio | `advance` in a motion library | Automatic selection | Explicit travel |
| --- | --- | --- | --- |
| Automatic | `"auto"` | Evaluate the guard | Yes |
| Travel only | `"travel"` | Skip | Yes |
| Disabled | `"disabled"` | Skip | Skip |

Automatic selection chooses the lowest priority number among matching automatic links. The probe uses the same rule. Travel minimizes the sum of priorities with a reverse shortest-path search. Equal costs keep the first outgoing link in the source. Changing the graph or the destination invalidates the cached route.

For example, these links let a move pass through a wind-up before the attack. The two-step route costs 2, and the direct route costs 5. Change the last priority to 1 to favor direct travel. Preserve the stable state IDs when moving a link between regions.

```json
[
  { "from": 1, "to": 2, "advance": "travel", "priority": 1, "blend": 3 },
  { "from": 2, "to": 3, "guard": { "after": 8 }, "priority": 1 },
  { "from": 1, "to": 3, "advance": "travel", "priority": 5 }
]
```

### Direct playback

In the animation graph, choose **Play**, select a state, and use **Travel**. Enter a state ID such as `#4` or a clip or pose name and choose **Find** to cycle through matches. Searching or selecting a state suspends the automatic view change. **Follow live** scrolls the active state back into view, even after a restore. Use **Auto** to return control to movement and combat. These commands are recorded in input replays. During a paused preview, use **Frame** to advance the fixed clock. Restoring a save keeps the animation panel open when the actor still has its graph.

Attach **MotionPlayback** to drive the same behavior from an actor. The registry supplies the following typed ports.

| Actor declaration | Behavior |
| --- | --- |
| `callback travel-motion(state: int, reset-on-teleport: bool);` | Choose the lowest total priority. Resolve ties in authored order. |
| `callback start-motion(state: int, reset: bool);` | Enter a state directly. Reset can restart the current clip. |
| `callback release-motion();` | Cancel travel or release the destination and resume automatic guards. |
| `callback motion-target() -> int;` and `callback motion-holding() -> bool;` | Read current intent and arrival status. |
| `signal motion-entered(previous: int, state: int);` | Observe a state entry on MotionGraph. |
| `signal motion-arrived(state: int, teleported: bool);` | Observe a completed request, including one that needed no movement. |
| `signal motion-rejected(state: int);` | A missing target ends the request and restores automatic playback. |

A travel request overrides pose guards, waits for authored frame holds and existing blends, and advances at most one edge per step. A valid disconnected target uses direct entry. With reset disabled it keeps the playback clock. The final clip keeps playing until another request or release. A sprite following the pose tries the node's clip first and then the Animator's pose mapping. Rust code can inspect the stable ID path with `MotionGraph::travel_path` or call `Session::travel_motion`, `start_motion` and `release_motion`.

```sh
"$studio" snapshot --project "$game" --scene 1 --view groups --actor 1 --output "$work/groups.png"
"$studio" snapshot --project "$game" --scene 1 --view project-groups --actor 1 --output "$work/project-groups.png"
"$studio" snapshot --project "$game" --scene 1 --view motion-transition --actor 1 --motion-state 1 --output "$work/link.png"
"$studio" snapshot --project "$game" --scene 1 --view variables --actor 1 --ticks 5 --output "$work/variables.png"
"$studio" snapshot --project "$game" --scene 1 --view motion-playback --actor 1 --motion-state 3 --ticks 8 --output "$work/travel.png"
```

The commands assume the original Field Kit scene order. The variables and playback views require an actor with scalar properties and a motion graph respectively. Omit `--ticks` on the variables view to inspect the initial values. A Play sequence with `--trace` also records motion entries, requests that complete or fail, group delivery and timer events.

When a scene has linked actors or directed playback, release preflight starts both the source and the installed copy. It checks state cursors, requests, crossfades, layers, transitions, group notifications, footstep events, cues and sampled skeletal transforms on every requested tick. These checks use the asset-space pose before procedural constraints. Inspect the `motion` counts in the level's `replay` entry. A sprite-only actor contributes poses and events but no joint samples.

### Direct camera shots

In **3D Edit → View → Sequencer**, set camera keys at frames 0 and 30. Select the first shot, name it, change the length to 45 frames and apply. The second shot now starts at 45. An event placed on an actor at frame 30 still fires at 30. Use **Play shot** to review framing without firing events and **Play on start** to run the sequence with the scene.

The [scene sequencer](../examples/game-editor/README.md#scene-sequencer) describes camera cuts, transitions, object tracks and undo. The single-view 3D player samples the same camera track as Studio. Multi-seat viewports keep their seat cameras. The flat 2D board uses its own camera.

## Host a multiplayer simulation

Use **NetworkSync** in Details to select a controlling player by placement ID. Choose **Everyone**, **Owner** or **Selected** for visibility. Add a field with component `Appearance` and path `yaw`. Enable owner writes only if the player should change this field. Position and spawned copies are separately opt-in. A hidden ancestor suppresses the entire subtree.

Enable player input by adding **InputActions** to the actor and listing allowed names in **NetworkSync → Remote action**. Both digital buttons and analog directions must be allowed. The input frame is a complete sample, with an empty held list and zero stick by default. A disconnect, loss of control or input timeout releases only that network source. Locally held buttons remain active.

### Local preview

```sh
"$studio" serve-state --project "$game" --level arena --address 127.0.0.1:4861
# While this is running, use another terminal.
"$studio" read-state --address 127.0.0.1:4861 --frames 20 \
  --input '{"actor":1,"held":["interact"],"stick":[0.75,0]}'
```

The local listener assigns the first free seat, then admits spectators once all seats are taken. Plain connections are restricted to loopback. Omit `--level` to use the entry scene. Scene names stay stable across file moves. Use `--installed` with an exported content directory to load the verified player version without the editor workspace or a local save.

A frame exposes the selected numeric and boolean fields, stable IDs, visible parent links and optional positions. The client never receives script source or a full save. A conditional field edit must supply the observed old value. For instance, when the first player sees a yaw of 21, it can send `--edits '[{"actor":1,"component":"Appearance","path":"yaw","expected":"21","value":"30"}]'`. Each batch is atomic. The command prints the reply and exits unsuccessfully if refused.

### Bind accounts to stable seats

Keep all identity directories and policy files outside the project. Each endpoint has its own `cert.pem`, `key.pem` and trusted `ca.pem`. The server validates the client certificate, then uses its own account table. The client checks the server certificate against the address or the explicit `--server-name`. For a player, the two files below map a verified account to a placement. Paths in `accounts.json` are relative to its directory and point to public leaf certificates.

```json
[
  {"id":17,"role":"player","certificate":"certs/north.pem"},
  {"id":29,"role":"player","certificate":"certs/south.pem"},
  {"id":47,"role":"viewer","certificate":"certs/spectator.pem"}
]
```

Use `seats.json` for the deployment-specific seat assignments.

```json
[{"account":17,"owner":1},{"account":29,"owner":2}]
```

```sh
"$studio" serve-state --project "$game" --level arena --address 127.0.0.1:4861 \
  --tls-dir "$identities/host" --accounts "$policy/accounts.json" --seats "$policy/seats.json" \
  --delta-ticks 2 --full-ticks 50 --input-timeout 25
"$studio" read-state --address 127.0.0.1:4861 --tls-dir "$identities/north" \
  --server-name localhost --frames 15 --input '{"actor":1,"held":["right"]}'
```

Use a server name listed on the server certificate. A non-loopback bind requires all three server options. A player must have exactly one stable seat. Viewers receive public projections only. Editor and room credentials cannot join a player stream. A duplicate connection is rejected while the original is alive. Reconnecting assigns a fresh stream and full baseline.

The simulation runs at 50 Hz. Delta intervals are 1–64 ticks. Full refreshes run every 1–60,000 ticks and must be at least one delta interval apart. An input sample lasts 1–3,000 ticks, defaulting to 50. Renew held input before it expires. Requests carry a sequence number and a published frame tick. The server accepts observations up to 64 ticks old and restricts conditional writes to one batch per observed tick. A reply identifies the server boundary. The first frame after it includes the simulated result.

### Use a native host

Build `//crates/xrack-game-editor:xrack-state` for a dedicated service. It shares the protocol and authentication options with Studio and always loads installed content. The binary has no desktop window or GPU renderer dependency.

```sh
bazel build --config=fast-ui //crates/xrack-game-editor:xrack-state
state="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-state"
"$studio" preflight --project "$game" --target content --ticks 180 --export "$work/content"
"$state" serve-state --project "$work/content" --level arena --address 127.0.0.1:4861
```

The non-windowed `xrack_game_editor` library exports `StateServer`, `StateClient`, `StateConfig`, `StateAccess` and `StateTiming`. An application can supply its own session via `bind_with` or start installed content with `open_installed`. The desktop editor adds `open_with` for workspaces. Run the service on a Tokio runtime and call `step` at the fixed interval. The client calls `poll`, then `sync` with its own `xrack_ecs::World` and `xrack_game::replication::Replica<ActorReplica>`. Only projected entities belong to this mirror. Use `input` and `request_edits` to submit commands and `reply` to consume acknowledgements.

The [local session test](../examples/game-editor/gameplay_test/state_channel.rs) covers hierarchy, visibility and reconnection. The [authenticated test](../examples/game-editor/secure_state_test.rs) uses temporary certificates and checks seat identity, spectator access, command rejection, input expiry and replica replacement. This native TCP channel has a 16-connection limit and 16 KiB request limit. Browser clients need a separate transport.

## Install a process extension

```sh
bazel build --config=fast-ui //examples/game-editor:lift_plugin
tool="$(bazel info bazel-bin)/examples/game-editor/lift_plugin"
"$studio" --project "$game" --editor-extension "$tool"
"$studio" import-model --project "$game" --extension "$tool" --key part.glb --source "$binary_stl"
```

[Mesh workshop](../examples/game-editor/lift_plugin.rs) adds a binary STL importer and a **Bearing** slider, checks exports and keeps the existing selection command. The [SDK](../crates/xrack-game/src/studio/plugin_api.rs) defines the typed process protocol. Only a launcher-supplied executable can register these capabilities. It has the permissions of the current user. Import and export checks stage their results. Inspector edits and selection commands use ordinary undo history. Cancel a running asset conversion before saving. Use `--editor-plugin` for a selection-only process.

Select an actor with **Appearance**, open **Details** and search for **Bearing** in the 3D viewport. The guide follows the selected scalar. Closing the window hides it immediately. Extensions can request heading, radius or height guides. They are non-pickable and absent from the standalone player. Studio draws them locally without calling an external process for every frame.

Use the same executable on a build host or during script debugging.

```sh
"$studio" preflight --project "$game" --target content --ticks 60 --extension "$tool"
"$studio" debug-actor --project "$game" --scene 2 --actor 3 --ticks 60 \
  --extension "$tool" --output "$work/gate-debug.jsonl"
```

Release extensions receive each installed scene's object and component counts. An error prevents publication. A trace analyzer receives the selected actor's event names, ticks, requested watch values and emitted pose, tilt and movement. It receives neither local variables nor script text. Its response can annotate an observed tick, but cannot change the session. The example reports the largest change of heading when at least two pose samples are available. To see a changing heading, use the [stateful actor fixture](../examples/game-editor/samples/stateful.xr) in a disposable copy of the project. The standard JSONL trace is unchanged. An analyzer accepts up to 4,096 observations in a 1 MiB request. The reply may contain up to 128 single-line notes of at most 512 bytes each.

## Publish

Run `preflight` before publishing. A rejected scene property reports its scene file, placement ID, component and field path. For example, `arena.xrscene: object #1: MotionGraph.graph.wires[0].priority (InvalidValue)` points at the first link on actor 1. The array index identifies a row in the source. Use the link's endpoints to locate its states on the canvas. Group membership errors name the duplicate row. Failed checks leave the source untouched and create no published directory.

- [Desktop and mobile release checks](game-readiness.md#release-checks) verify every level and restore a checkpoint before publishing.
- [Static browser releases](../bindings/web/studio/README.md) compile the native game simulation and actor scripts to WebAssembly. Test the resulting site with an actual browser and GPU.
- [Full-quality queue comparisons](game-readiness.md#compare-frame-queues) distinguish render throughput, input age, GPU completion and window presentation.

## Follow actor signals

During a monitored XRack actor invocation the inspector lists emitted signals in order, including arguments. A breakpoint condition such as `signal.pose >= 1` is entered as the source `signal.pose`, the comparison and the numeric threshold. The count belongs to that invocation and is checked after a successful ECS batch. The trace records up to 128 emissions and the first 16 arguments of each emission. Display strings are limited to 128 characters. Truncation of the emission list disables count conditions for that sample. Actor trace JSON Lines expose `signals` and `omitted_signals`. A `signal.name` watch reads the count alongside component field watches.

## Review external source edits

When a texture, mesh or material changes outside Studio, ask which asset keys and saved levels depend on the modified input. Close Studio or save drafts before publishing.

~~~sh
"$studio" reimport-changed --project "$game"
"$studio" reimport-changed --project "$game" --apply "$reviewed_token"
~~~

Read `changed`, `unindexed`, `missing`, `affected`, `scenes`, `added_inputs` and `retired_inputs`. Supply the `token` from the reviewed preview. A project without recorded fingerprints treats its inputs as unindexed. Missing files must be restored or relinked first. The preview reloads affected model dependencies and validates the candidate catalog. The apply command recomputes the plan and checks sources and manifest before replacing `assets.json`. Each touched key advances once. Retired files stay on disk. Run the normal cook command for a new bundle.

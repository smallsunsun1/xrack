# From a Studio scene to a playable build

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

The visual editor can modify a bounded subset of statements. If a valid actor uses a feature outside that subset, Studio keeps the original text and offers a read-only view with source locations. You can still edit the source, run Play and inspect interpreter stops. The graph limit of 128 nodes and eight nested statement levels applies to visual editing. The [actor host](../crates/xrack-game-editor/src/logic/script.rs) separately enforces a 32 KiB source limit, up to 48 stored scalar properties, a bounded work estimate and up to 256 distinct scripts per scene. Loops use a literal array or an immutable local initialized from a literal array of at most 256 elements. Nested loops and local function calls count toward the same budget. Recursive helpers, dynamic component paths, unregistered host methods, imports and resource URLs are rejected for portable actors. A project HUD can use its declared UI imports.

```sh
"$studio" debug-actor --project "$game" --scene 2 --actor 3 --ticks 60 \
  --watch Appearance.yaw --output "$work/gate.jsonl"
```

The [stateful actor fixture](../examples/game-editor/samples/stateful.xr) exercises the same signal and field behavior with the compiler, interpreter, Rust AOT and Play.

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

The switch owns at most one active tree. Each request is applied after actor evaluation in placement order. The pool budget counts all copied entities. A copied tree cannot contain another spawner. Remove any external references before recycling.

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

New projects and saved imports record source fingerprints. For an existing project with all inputs present, run `asset-paths --project "$game" --index`. After an external move, inspect `asset-paths --project "$game"`. Each missing row lists matching candidates. Only unique matches appear in `suggested`. Save the reviewed array as a plan, then use the [asset move commands](game-sessions.md#move-inputs-and-share-asset-packs). Rebuilding the index requires the original inputs, so index before moving files.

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

Select an actor and open **Animation**. **Save library** writes a new `.xrmotion` asset. **Link library** installs it for the selection and refreshes existing users of its key in that scene. **Make local** detaches the selected graphs and preserves their resolved values. Refreshing a library preserves per-state clip, pose, loop and position overrides. Undo the transaction to restore every affected actor.

```json
{
  "version": 1,
  "key": "Hero",
  "root": "main",
  "regions": {
    "main": {
      "entry": 1,
      "children": ["movement"],
      "states": [{"id": 3, "pose": "cast", "clip": "Attack", "repeat": false, "position": [500, 60]}],
      "links": [
        {"from": "movement", "to": 3, "guard": {"on":"cast"}, "blend": 4},
        {"from": 3, "to": "movement", "guard": {"after":20}, "blend": 3}
      ]
    },
    "movement": {
      "entry": 1,
      "states": [
        {"id": 1, "pose": "idle", "clip": "Idle", "repeat": true, "position": [20, 60]},
        {"id": 2, "pose": "travel", "clip": "Walk", "repeat": true, "position": [260, 60]}
      ],
      "links": [{"from":1,"to":2},{"from":2,"to":1}]
    }
  }
}
```

A transition to a region enters its entry state. A transition from a region applies to each of its descendant states. Child links take priority over parent links. The same state may receive transitions from several regions, but each region can have only one parent. Keep IDs unique within the library and maintain them across versions. Compilation validates the flattened graph, including its 64-state and 64-link budgets. Rust tools can use [MotionSet](../crates/xrack-game/src/graph/motion.rs) to group states and replace regions. Runtime animation sampling, marker delivery, saves and debugging use the regular MotionGraph.

## Preview selected fields on a network

Add **NetworkSync** in Details to an object. Pick the controlling player by placement ID. Choose **Everyone**, **Owner** or **Selected** for visibility. Add a field row with component `Appearance` and path `yaw`. Enable owner input only if the owner should be able to change it. Enable position or spawned copies separately. Keep the object under a visible parent. Hidden ancestors suppress their descendants.

```sh
"$studio" serve-state --project "$game" --address 127.0.0.1:4861
# Run in another terminal.
"$studio" read-state --address 127.0.0.1:4861 --frames 30
```

The local preview assigns the next available seat and sends a per-connection full frame followed by deltas. A reconnect receives a new baseline. The client only sees selected numeric and boolean fields. An owner edit carries the expected old value. Invalid, stale and unauthorized batches leave the world unchanged. See the [two-client test](../examples/game-editor/gameplay_test/state_channel.rs). These commands bind to loopback only. For authenticated deployments use a trusted server to select the viewer identity passed into `Session::project_state` and `Session::apply_peer_fields`. Keep access to full editor previews restricted to trusted collaborators.

## Install a process extension

```sh
bazel build --config=fast-ui //examples/game-editor:lift_plugin
tool="$(bazel info bazel-bin)/examples/game-editor/lift_plugin"
"$studio" --project "$game" --editor-extension "$tool"
"$studio" import-model --project "$game" --extension "$tool" --key part.glb --source "$binary_stl"
```

[Mesh workshop](../examples/game-editor/lift_plugin.rs) adds a binary STL importer and a **Bearing** slider, checks exports and keeps the existing selection command. The [SDK](../crates/xrack-game-editor/src/plugin_api.rs) defines the typed process protocol. Only a launcher-supplied executable can register these capabilities. It has the permissions of the current user. Import and export checks stage their results. Inspector edits and selection commands use ordinary undo history. Cancel a running asset conversion before saving. Use `--editor-plugin` for a selection-only process.

## Publish

- [Desktop and mobile release checks](game-readiness.md#release-checks) verify every level and restore a checkpoint before publishing.
- [Static browser releases](../bindings/web/studio/README.md) compile the native game simulation and actor scripts to WebAssembly. Test the resulting site with an actual browser and GPU.
- [Full-quality queue comparisons](game-readiness.md#compare-frame-queues) distinguish render throughput, input age, GPU completion and window presentation.

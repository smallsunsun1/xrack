# Ship a reusable game mechanic

[Wave](../examples/game-editor/samples/wave.xr) creates 20 enemies on the first tick and removes the second on tick three. The project provides the enemy prototype. The kit supplies the behavior, a positioning function, a record and an optional shop offer.

## Build a kit

Use the standalone Studio executable from the checkout. The output must be a new directory.

```sh
bazel build --config=fast-ui //:studio
studio="$(bazel info bazel-bin)/crates/xrack-game-editor/xrack-studio"
work="$(mktemp -d)"
"$studio" build-kit --source examples/game-editor/samples --output "$work/waves"
```

A kit directory holds [kit.json](../examples/game-editor/samples/kit.json) and its actor sources. Names are unique file stems, ignoring ASCII case. Choose a positive revision and one to 32 actor entries. A module can import up to 16 sibling files and the linked actor can include up to 32 distinct dependencies at depth 16. Each library exports one record or a stateless global containing public pure functions. The linker rejects cycles, conflicting exports, aliases, symlinks and paths outside the directory. The regular compiler and actor execution budgets apply after linking.

Use `KitBuilder::build` repeatedly in a watch process. It compares the actual bytes of each actor and its transitive dependencies. Only affected entries pass through the linker again. The existing actor program cache reuses identical results. Inspect `builder.rebuilt` after a successful build. A failed build preserves the old graph. The one-shot CLI starts a fresh builder on each invocation.

## Install and upgrade with Studio

Build the kit above and choose the placement that owns the spawner. A second placement defines its prototype. The following example uses the arena in the Field Kit.

```sh
"$studio" new "$work/demo.xrgame" --template field-kit
"$studio" install-kit --project "$work/demo.xrgame" --kit "$work/waves" \
  --level arena --placement 4 --prototype 5 --actor wave --output "$work/first.xrgame"
"$studio" preflight --project "$work/first.xrgame" --target content --ticks 6
```

Studio exports a fresh authoring project. The new directory contains `kits.lock.json`, the installed source and the resources owned by each kit. Keep the lock with the project. Other files outside Studio's export set remain in the original directory. Declare minimum revisions in the manifest with `"requires": {"combat": 2}`. Install dependencies first. Studio rejects missing versions, cycles and duplicate placements.

To upgrade, rebuild the kit with a higher revision and use `install-kit --upgrade` on the installed project with a new output directory, the same level, placement and actor. The command checks the old source and definitions, validates the new project and advances the simulation before publication. A conflict leaves the input intact. It never executes an arbitrary installation script.

## Resource definitions

A [resource catalog](../crates/xrack-game/src/campaign/catalog.rs) can be embedded in either the kit manifest or play.json as `resources`. [Emberwatch](../examples/emberwatch/kit.json) links a Warden to a combat ability, an effect, loot and an item. Each definition has a stable key. Reference types and quantities are validated at load. A custom data record can mix scalar values and checked references.

```json
{
  "kind": "data",
  "schema": "encounter",
  "fields": {
    "boss": {"target": "warden", "schema": "enemy"},
    "reward_gold": 8,
    "repeatable": false
  }
}
```

A host can resolve a typed reference with `catalog::resolve(&settings.resources, "warden", "enemy")?`. Instance state such as remaining health and cooldowns belongs to the simulation.

## Use the SDK

A Rust host can install the same kit into multiple projects. Call this for a placement with a TreeSpawner component pointing at the desired authored enemy root. Avoid overwriting an existing XRack component.

```rust
fn install_wave(
    root: &std::path::Path,
    profile: &xrack_game_editor::GameProfile,
    map: &mut xrack_game::map::WorldMap,
    owner: xrack_ecs::EntityRef,
) -> std::io::Result<()> {
    let kit = xrack_game_editor::logic::kit::Kit::load(root)?;
    kit.attach("wave", owner, map, profile)
}
```

Attach checks component references and script endpoints on a staged map. To bring the shop and starting values into a game, call `kit.install_resources(&mut settings, &levels)` before configuring the profile. Conflicting defaults, numeric item IDs or named keys reject the merge. A shop key identifies a definition across authoring changes. Saves refer to item IDs, so keep shipped IDs stable. Use `settings.offer("blade")?.definition()` for the same inventory item in a loot table.

For custom native systems use the [Cargo GameModule API](cargo-game.md#register-a-game-module). The kit loader only reads data and XRack source. Native code stays under the host's control.

## Spawn and retire safely

The portable XRack callbacks on TreeSpawner are registered in the [component API](../crates/xrack-game-editor/src/play/trees.rs). Use the argument names and types shown in the Wave source.

| Operation | Behavior |
| --- | --- |
| `spawn-tree(x, y)` | Queue a complete hierarchy at map coordinates. |
| `tree-count()` | Count this placement's live roots at the beginning of the step. |
| `tree-at(index)` | Return an EntityRef in increasing placement order. An absent entry has id zero. |
| `recycle-instance(id)` | Retire one owned root. A foreign or stale ID is rejected. |
| `recycle-tree()` | Retire the oldest live root. |

Each owner may submit 64 commands per tick. The runtime applies them in owner order, preserving each owner's request order. Consecutive creations or consecutive removals from the same owner form one transaction. An invalid position, over-capacity wave or stale external reference rejects the batch. Changing the operation or owner starts a new transaction. The pool counts every spawned entity, including children, up to 128 per session. A spawned actor can summon another externally authored prototype up to four levels deep. Recycle those summons before recycling the parent.

Rust systems can use `Session::spawned_trees`, `resolve_tree` and `recycle_tree`. A handle belongs to the session's placement space. Never transfer one to an unrelated scene. The [EntityRef](../examples/game-editor/samples/EntityRef.xr) port carries a typed ECS placement reference in the interpreter, native AOT and browser AOT adapters. The runtime checks ownership. A reference cannot be stored as an actor property across levels. Use `Session::spawn_trees_at` or `retire_trees` for batched placement IDs and `recycle_trees` for owner-scoped handles.

When measuring this path, run the `wave_batch_is_atomic_and_matches_scalar_sessions` test with `--nocapture`. It alternates the order of the two paths and checks both active and retired checkpoint digests. The timings cover creation and retirement on the CPU, excluding scene loading, rendering and checkpoint encoding.

## Check a fresh installation

```sh
"$studio" new "$work/Field.xrgame" --template field-kit
"$studio" preflight --project "$work/Field.xrgame" --target content --ticks 3 \
    --play-scene board --play-input examples/game-editor/samples/check-board.json \
    --export "$work/installed"
```

The trial buys and equips the blade and expects 25 gold. It runs against the staged content. The recording is replayed from a fresh world and separately verified against the named campaign level. A failed assertion stops publication. The report includes the batch and event counts. Use `--verify-trial` for external game hosts. A local input trial checks one level and invokes gameplay actions directly. It does not click a platform window or verify store packaging.

## Read the same motion from different controllers

`xrack_game::locomotion::Motion::sample` reads the last resolved platform, capsule or top-down movement. The HUD can declare `grounded` (bool), `move-speed` and `vertical-speed` (float, metres per second), and `locomotion` (string). Vertical speed is positive upwards. A missing sample reports `none` in the HUD. The phases are idle, moving, rising, falling, climbing and wall-sliding.

For continuous planar queries use `Projection::cast_moving` with both displacements for the same fixed step. The sweep assumes fixed orientations. Perspective hosts can use `HierarchicalLod::project_pixels` with world-space bounding radii, vertical field of view in radians and actual viewport height. Use a larger exit threshold to reduce switching. Invisible members and missing proxies keep the visible originals.

## Replace shared models

Use `import-assets --replace` with the same namespace used to import the pack. By default this is a dry run. Add `--apply` after review. Every incoming key must already exist. The importer checks source node paths and parents, animation clip selectors, material variants and slots, then writes a fresh set of files and switches the manifest. Scene references keep their keys. A renamed clip or moved node needs an explicit content migration. Validate the actual animation, skin weights, physics and attachments in Play after reimport.

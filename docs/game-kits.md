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

A kit directory holds [kit.json](../examples/game-editor/samples/kit.json) and its actor sources. Names are unique file stems, ignoring ASCII case. Choose a positive revision and up to 32 actor entries. A resource-only kit can omit actors. A module can import up to 16 sibling files and the linked actor can include up to 32 distinct dependencies at depth 16. Each library exports one record or a stateless global containing public pure functions. The linker rejects cycles, conflicting exports, aliases, symlinks and paths outside the directory. The regular compiler and actor execution budgets apply after linking.

Use `KitBuilder::build` repeatedly in a watch process. It compares the actual bytes of each actor and its transitive dependencies. Only affected entries pass through the linker again. The existing actor program cache reuses identical results. Inspect `builder.rebuilt` after a successful build. A failed build preserves the old graph. The one-shot CLI starts a fresh builder on each invocation.

## Install once, then bind placements

Installation resolves the resource graph and records the package source in `kits.lock.json`. A binding selects a scene, placement and one exported actor. The same installed actor can appear at many placements and in multiple levels. Instances own their own state and keep separate component data.

From the repository root, build Studio as shown above and use two spare placements in the Field Kit arena.

```sh
"$studio" new "$work/demo.xrgame" --template field-kit
"$studio" build-kit --source examples/emberwatch --output "$work/guards"
"$studio" install-kit --project "$work/demo.xrgame" --kit "$work/guards" \
  --output "$work/installed.xrgame"
"$studio" bind-kit --project "$work/installed.xrgame" --name emberwatch \
  --level arena --placement 4 --actor Warden --output "$work/first.xrgame"
"$studio" bind-kit --project "$work/first.xrgame" --name emberwatch \
  --level arena --placement 5 --actor Warden --output "$work/pair.xrgame"
"$studio" preflight --project "$work/pair.xrgame" --target content --ticks 60
```

Binding preserves the placement's geometry. Add a model separately for the desired appearance. A Wave binding also needs `--prototype` to select an external authored root. The original combined `install-kit --level ... --placement ... --actor ...` command remains available.

To upgrade, rebuild with a greater revision and run `install-kit --upgrade` on the last project with a fresh output directory. Studio checks all package versions and rematerializes affected actors and dependents, including placements in other scenes. If an installed component or owned resource was changed locally, the transaction fails before publishing the output. Keep the authoring lock file with the project. The previous single-placement lock format is not accepted. Retain a copy of your source project and install again from the clean source for this development revision.

## Resource definitions and namespaces

Define resources once in [kit.json](../examples/emberwatch/kit.json). The `bindings` object maps actor names to enemy keys. For example, binding Warden to warden adds a resource reference, Attributes, Skill and CastTiming. A loot resource can create a LootTable. Items in live inventory require stable numeric IDs. A shop and a drop can share an ID when their stack size, equipment slot and bonuses agree. Conflicting definitions are rejected before installation. New sessions evaluate resource-backed components against the active catalog. Restoring a checkpoint retains the saved state.

Each package owns `kit::key` in the installed project. Within a package, a local name wins. An unqualified external name must match exactly one direct dependency. Use an explicit name when two packages export the same key. A dependent manifest can contain the following declaration alongside its actor names and revision.

```json
{
  "requires": {"emberwatch": 2},
  "resources": {
    "sentry": {"kind": "enemy", "health": 40, "ability": "emberwatch::cleave"}
  }
}
```

A build checks local types, names and source. References into declared dependencies resolve at installation using minimum revisions. Missing dependencies, cycles, ambiguous references, wrong schemas and conflicting defaults reject the transaction. The package loader only reads data and XRack code. Native plugins are registered by the host.

A self-contained Window imports its local catalog with `import { GameData, EnemyResource } from "kit.json";`. The compiler checks references, creates typed declarations before lowering to MLIR, and tracks the JSON input. `GameData.warden.health` and `GameData.warden.ability.damage` work in AOT and interpreter builds. Name the file in Bazel `sources`. A standalone Window requires a closed catalog. Dependency resolution across installed packages belongs to Studio. See [Emberwatch](../examples/emberwatch/game.xr).

Durations are written with units such as `"550ms"` or `"1.5s"`. The minimum resolution is one millisecond. At 30 Hz the first duration becomes 17 ticks, at 50 Hz it becomes 28. Both paths round up once. The runtime owns mutable health, inventory and cooldowns. The common rules consume elapsed steps before accepting new actions. An accepted hit updates health before damage notification, and a lethal hit sends defeat after damage. A paused simulation consumes no steps.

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

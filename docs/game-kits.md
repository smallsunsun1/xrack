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

A kit directory holds [kit.json](../examples/game-editor/samples/kit.json) and its actor sources. Names are case-insensitively unique file stems. A kit has a positive revision and one to 32 actors. A build resolves up to 16 sibling imports per actor. Each library exports a single record or a stateless global containing public pure functions. Aliases, subdirectories, nested imports, links to external files, and executable plugins are excluded. Each linked script must fit the actor source and execution budgets.

Keep authoring the original sources. The compiler and language server resolve ordinary XRack names there. The emitted files contain the dependencies and can travel with a scene. Change a helper, rebuild into a new directory and review the regenerated actors before upgrading. Already installed scenes keep their previous source until explicitly updated.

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
| `tree-at(index)` | Return a placement ID in increasing order, or zero outside the list. |
| `recycle-instance(id)` | Retire one owned root. A foreign or stale ID is rejected. |
| `recycle-tree()` | Retire the oldest live root. |

Each owner may submit 64 commands per tick. The runtime applies them in owner order, preserving each owner's request order. Each hierarchy has its own commit boundary. A failure in a later request does not reverse earlier commits. The pool counts every spawned entity, including children, up to 128 per session. A spawned actor can summon another externally authored prototype up to four levels deep. Recycle those summons before recycling the parent.

Rust systems can use `Session::spawned_trees`, `resolve_tree` and `recycle_tree`. A handle belongs to the session's placement space. Never transfer one to an unrelated scene. The example XRack record wraps a numeric ID. The runtime checks ownership when a command crosses into the host.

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

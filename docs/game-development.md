# Game development in XRack

Choose the smallest working game for the behavior you want to build.

| Development task | Runnable starting point | API or workflow |
| --- | --- | --- |
| Build a new grid game with 2D and 3D views | [Switchyard](../crates/xrack-lsp/vscode/templates/switchyard/README.md) | [VS Code project creation](editor.md#start-a-2d3d-game-project), stage grid, markers, checkpoints |
| Author tile levels and program puzzle logic | [Marker Workshop](../examples/beacon-relay/marker-workshop.xr) | [Stage editing](editor.md), `.xrstage`, Tiled stage import, live preview |
| Build a Rust game without an application DSL | [Phase Lock](../examples/rust-native/src/lib.rs) | [Native Rust views](cargo.md), state selections, timing and picking |
| Run a world with independent entities | [Ironwood](../examples/ironwood/README.md) | [ECS](ecs.md), continuous movement, map authoring, fixed ticks, AI and replay |
| Validate the player outside a window | [Ironwood simulation](../examples/ironwood/headless.rs) | Headless tests, map validation, command recordings, deterministic seeds |

## Open the standalone game editor

Run the [map editor](../examples/game-editor/README.md) to edit a Tiled point layout without loading a particular game. It supports nested parent links, linked subtree prefabs, local model imports and a 3D preview.

## Author a continuous world

The optional [xrack-game](../crates/xrack-game/src/lib.rs) library works with ordinary Rust games and XRack hosts. Its [map module](../crates/xrack-game/src/map.rs) uses a finite, orthogonal Tiled JSON map containing a single point object layer. A point has a positive ID, a class and pixel coordinates. Its class is taken from `class` or `type`. Positions round to integral pixels. The top left is the origin. Game code determines the conversion to world units and the meaning of each class.

The map loader bounds input to 2 MiB and 8,192 points. Shifted layers, external object templates and tile objects are unsupported. The [stage editor](editor.md) handles grid games with a different tile and marker format. Arbitrary Tiled projects with hand-drawn tile layers cannot be round-tripped by this point loader.

```rust
use xrack_ecs::World;
use xrack_game::map::{History, ObjectLayer, Placement, WorldMap};

fn main() -> std::io::Result<()> {
    let mut map = WorldMap::new([40, 25], [32, 32])?;
    let id = map.place("spawn", [32, 64])?;
    let mut history = History::new(map, 64);
    let mut world = World::new();
    let mut layer = ObjectLayer::default();

    let initial = layer.sync(&mut world, history.current())?;
    let actor = initial.spawned[0];
    history.edit(|draft| {
        if let Some(point) = draft.get_mut(id) {
            point.at = [96, 64];
        }
        draft.validate()
    })?;
    let delta = layer.sync(&mut world, history.current())?;
    assert_eq!(delta.moved, [actor]);
    assert_eq!(world.get::<Placement>(actor).map(|p| p.at), Some([96, 64]));

    assert!(history.undo());
    layer.sync(&mut world, history.current())?;
    assert_eq!(world.get::<Placement>(actor).map(|p| p.at), Some([32, 64]));
    Ok(())
}
```

Use one `ObjectLayer` for each map instance. The layer spawns a `Placement` component for each point. Attach gameplay components to the returned handles. A moved point keeps its entity and other components. Removing the point or changing its class retires the entity. Unchanged rows keep their change ticks. Call `clear` on the owning world when unloading a level. Tiled IDs are local to a file. A point deleted from gameplay but still present on the map will reappear on the next synchronization. Keep gameplay state such as collected items separate from editor synchronization.

### File and draft lifetime

1. Use `MapFile::new(path)` to create a file session. `load(check)` parses and validates a draft before accepting it. Pass your game's layout validation as the check.
2. Make each brush stroke a single `History::edit` operation. Call game validation at the end of that closure. An error keeps the prior draft and its redo history.
3. Keep a separate ECS world for the editor. Instantiate a fresh match only after the user chooses to play. This avoids leaking damage, fog or AI state into the layout.
4. Call `MapFile::save` and then `history.mark_saved()`. A new file is created without replacing an existing file. Before replacing a previously loaded file, the session compares its current bytes to the last read. On conflict, reload or save a separate copy. Concurrent writers still need external coordination.

### Gameplay services

[NavGrid](../crates/xrack-game/src/navigation.rs) samples a continuous plane. Configure its origin, dimensions and step. Stamp circular obstacles with their radius plus agent clearance. Supply a terrain predicate and a swept edge test. `path_toward` uses the existing runtime Grid A* search and can return a partial path. Check the destination explicitly. `reachable` and `near` check connected areas and interaction distance around occupied goals. [Ironwood navigation](../examples/ironwood/routing.rs) also handles formation placement and local steering.

[ControlPoint<T>](../crates/xrack-game/src/objectives.rs) is an ECS component usable independently of a particular team type. Each tick, supply the sole qualifying claimant or `None` to interrupt progress. The capture event gives the previous owner, new owner and a first-capture flag for one-time rewards. [Ironwood sites](../examples/ironwood/frontier.rs) supply the rules for territory, healing and resource delivery.

## Edit a terrain and shared prefabs

The [terrain library](../crates/xrack-game/src/terrain.rs) models an XZ plane with its origin at the centre. A grid with W × H cells stores (W + 1) × (H + 1) signed heights and W × H materials. Sample spacing and stored heights use centimetres. Stroke coordinates, collision radii and sampled elevations use metres.

```rust
use xrack_game::terrain::{Brush, Surface, Terrain};

fn main() -> std::io::Result<()> {
    let mut ground = Terrain::sample([60, 36], 50, |_| 0, |_| Surface::Grass)?;
    ground.stroke([-6., 2.], [-4., 2.], 2., Brush::Raise(30), false)?;
    ground.stroke([0., -9.], [0., 9.], 1., Brush::Paint(Surface::Water), false)?;
    let water = |s| s == Surface::Water;
    assert!(!ground.clear([-2., 0.], [2., 0.], 0.4, water));
    ground.stroke([-2., 0.], [2., 0.], 1., Brush::Paint(Surface::Bridge), false)?;
    assert!(ground.clear([-2., 0.], [2., 0.], 0.4, water));
    Ok(())
}
```

Each stroke samples a swept brush once per affected vertex or cell. The last argument adds a 180° rotational copy. `Terrain::elevation` samples the same triangle diagonal as `mesh` and `textured_mesh`. Bind the resulting immutable mesh to a `Model3D` through `mesh-asset`. A game supplies material colours, textures, passability and gameplay rules. Attach the grid to `map.scene.terrain` and use `History::edit` to validate the entire operation before publishing.

[Scene authoring](../crates/xrack-game/src/authoring.rs) stores shared definitions and instances. `map.capture_prefab(name, &ids)` captures point classes and offsets relative to a common origin. `instantiate` creates fresh object IDs. `translate_group` moves the origin and all children together. Editing a member directly overrides its offset or class. `apply_prefab` updates matching defaults in the other instances, preserving independently overridden fields. `reset_instance` reapplies the defaults and `map.scene.detach` removes the link. Removing a member detaches its entire instance.

A map stores arbitrary-depth parent edges independently of prefab membership. Use `WorldMap::reparent` to keep world positions, `hierarchy` for parent-first order and `move_subtree` for atomic movement. Removing a parent promotes its direct children to roots. Capture a subtree in hierarchy order to keep its edges when instantiating. A point can belong to only one shared definition at a time. The [World Inspector](editor.md#editing-prefab-hierarchies) edits hierarchical DSL prefabs. For runtime ownership and physics, use [SceneBridge](ecs.md#scene-lifetime). The map file embeds authored terrain and prefab metadata in a Tiled string property called `xrack.scene.v1`. Preserve the property and referenced IDs when editing in another tool.

## Gameplay and rules

The [gameplay module](../crates/xrack-game/src/gameplay.rs) exposes four fixed-step services. Use `Ability::check` for command feedback and `commit` after validating the caster and target. Store custom costs and cooldowns in `map.scene.abilities`, keyed by a stable game-defined name. The game must validate allowed keys and numeric ranges. `Effects<K>` supports replacement, strongest-wins refresh and capped addition, with ordered expiry. `Trigger` counts events or an uninterrupted condition and latches completion. A reactive `Behavior` tree evaluates guards in priority order on every decision step. Keep persistent observations in the game blackboard.

[Ironwood](../examples/ironwood/tactics.rs) uses these services for unit tactics, timed buffs, maintenance and mission progress. Its [commander](../examples/ironwood/director.rs) uses a reactive selector for defence, scouting and attack waves. The [new recording header](../examples/ironwood/link.rs) distinguishes gameplay rules from map encoding. IW11 records the stronghold and campaign rules. The reader accepts IW10 and unprefixed layout recordings under their original rules. Two-player sessions use a separate bounded TCP input exchange. See [duel setup](../examples/ironwood/README.md#双人对战).

### Campaign objectives

Store an ordered list of `xrack_game::objectives::Mission` in `map.scene.missions`. Each stage specifies an objective key, a target and a gold reward. Create a separate `Campaign` for each side. Call `advance` with the current measurement. Only the transition that completes a stage returns a reward. Keep counters for the active stage in the game state and reset them at that transition. Ironwood validates the five supported objective keys, reachable ranges and a six-stage limit in [realm.rs](../examples/ironwood/realm.rs). The encounter controller samples the objectives after combat and territory capture.

## Test a map without rendering

```sh
bazel run //examples/ironwood:simulate -- --map forest --export-map "$HOME/woodland.tmj"
bazel run //examples/ironwood:simulate -- --map-file "$HOME/woodland.tmj" --ticks 0
bazel run //examples/ironwood:simulate -- --map-file "$HOME/woodland.tmj" --seed 42 --bot hard --ticks 2400
bazel run --config=fast-ui //examples/ironwood:play -- --edit-map "$HOME/woodland.tmj"
bazel test //crates/xrack-game:game_test //examples/ironwood:simulation_test
```

Ironwood stores one bank of a symmetric scenario. Its [scenario validator](../examples/ironwood/maps.rs) checks initial armies, resource access, camp footprints and navigable approaches. `IW08` recordings embed the validated point layout. `IW09` includes terrain or prefab definitions and uses its own header to prevent older readers from ignoring these fields. Built-in matches retain `IW07`. The same data drives resume and a read-only local spectator. See the [workshop guide](../examples/ironwood/README.md#战场工坊) for map classes, keyboard commands and restrictions.

Use [interaction tests](../examples/ironwood/interaction_test.rs) to check the interpreter, generated UI, gestures, file conflicts and replay. Use [GPU tests](../examples/ironwood/gpu_test.rs) for rendered output. Headless simulation alone does not measure graphics performance or validate cross-platform networking.

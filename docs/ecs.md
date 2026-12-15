# Rust game simulation with XRack

[Ironwood](../examples/ironwood/README.md) runs at 20 ticks per second. Its match owns a [World](../crates/xrack-ecs/src/lib.rs). The UI receives visible transforms, animation clips and HUD values. The ordinary UI and interpreter targets keep their original dependency graphs.

| Use case | Cargo in this checkout | Bazel |
| --- | --- | --- |
| Simulation with manual trait implementations | `xrack-ecs` with `default-features = false` | `//crates/xrack-ecs:xrack_ecs_core` |
| Simulation with derives | `xrack-ecs` | `//crates/xrack-ecs:xrack_ecs` |
| 3D projection, animation and physics adapters | `xrack-game` and `xrack-ecs` | `//crates/xrack-game:xrack_game` and `//crates/xrack-ecs:xrack_ecs` |
| Desktop with the game APIs | `xrack` with feature `game` | `//crates/xrack:xrack_with_game` |

Choose one ECS library target for a binary. The game adapter uses the one with derives. Cargo feature `ecs` on the desktop crate enables only the ECS extension. Feature `game` also exposes `xrack::game`. When the application depends only on the desktop crate, use `#[derive(xrack::ecs::Component)]` with `#[ecs(crate = xrack::ecs)]` on the type. The UI trait `xrack::Component` retains its existing meaning.

## One fixed step

```rust
use xrack_ecs::{Component, Resource, Schedule, World};

#[derive(Component)]
struct Position(i32);

#[derive(Component)]
struct Speed(i32);

#[derive(Resource)]
struct Steps(u32);

fn main() -> Result<(), xrack_ecs::ScheduleError> {
    let mut world = World::new();
    let actor = world.spawn((Position(3), Speed(2)));
    world.insert_resource(Steps(0));

    let mut schedule = Schedule::new();
    schedule.add("move", &[], |world, _| {
        for (_, position, speed) in world.join_mut::<Position, Speed>() {
            position.0 += speed.0;
        }
        if let Some(steps) = world.resource_mut::<Steps>() {
            steps.0 += 1;
        }
    });
    schedule.read("retire", &["move"], |world, commands| {
        for (id, position) in world.query::<Position>() {
            if position.0 >= 7 {
                commands.despawn(id);
            }
        }
    });
    schedule.run(&mut world)?;
    assert_eq!(world.get::<Position>(actor).map(|p| p.0), Some(5));
    schedule.run(&mut world)?;
    assert!(!world.contains(actor));
    Ok(())
}
```

Call `run` once per simulation tick. A game decides how to advance time, pause, queue input and record events. [Ironwood's step](../examples/ironwood/battle.rs) first processes faction decisions and camps. Its schedule advances effects, queued orders and navigation resets. Movement and targeting then run in creation order so later actors observe earlier movement. Impacts and visibility follow.

## Storage and ordering

- Every entity has a world identity, a slot and a generation. Despawn, clear and match restart invalidate old handles. `try_spawn` rejects duplicate types before allocating. Tuple bundles support zero through eight components. Use `insert` to attach additional types.
- Each component type owns a sparse index and packed values. `query`, `join`, `without` and `join_mut` iterate packed rows. Removal can move the last row. Use `entities` or `ordered` for creation order. `lookup` resolves one column once for repeated reads.
- Use `get_two_mut` for two different entities in one column. Use `get_pair_mut` for two different columns on one entity. Invalid or overlapping borrows return `None`. A mutable join of identical types yields no rows.
- Save a cursor with `revision()`. `added` and `changed` report live rows since that cursor. Obtaining mutable access marks a row changed. `structure_changed` covers removals, additions and world replacement. Cursors track components and entity lifetimes only.
- Components and resources require `Send + Sync + 'static`. Keep UI signals, `Rc` handles, scene scopes and physics worlds on their host thread. `inspect` returns sorted component names and declared struct fields for tooling. `#[ecs(skip)]` omits a field from this metadata. Its value still lives in the component.

## Systems and publication

The [scheduler](../crates/xrack-ecs/src/schedule.rs) validates names, dependencies and cycles before running systems. It caches the dependency graph until registration changes. Systems ready together form a wave in registration order. Direct writes by an exclusive system are visible immediately. Deferred commands publish at the end of the wave, in registration order and then submission order. Add an explicit dependency when a consumer needs a producer's deferred changes.

Serial execution is the default. With `Execution::Parallel`, consecutive read-only systems in one wave can use scoped worker threads. They receive a shared world and separate command buffers. Writers have exclusive access. Use commands for deterministic effects and keep external side effects out of parallel readers. Ironwood keeps its order-sensitive gameplay serial.

## Scene lifetime

Use [SceneFrame](../crates/xrack-game/src/lib.rs) to transfer a complete projection. `extract` reads `Instance3D<K>` and optional `AnimationState`. `project` accepts a visibility predicate and a custom pose mapping. Ironwood consumes those rows directly in its presentation code.

For native scene objects, register a `Prefab3D<T>` per key on a UI-owned `SceneBridge<K, T>`. Apply complete frames with `sync` or call `sync_world` next to the simulation. The latter skips an unchanged world, scans change ticks for stable structures and reconciles the full population after structural edits.

Removing a projected entity, switching its prefab key or filtering it out retires its node and descendants. Keep authoritative gameplay physics separate from a visibility-filtered projection. Attach only scene-owned handles to `node_mut(id)` using `own_body` or `own_joint`. `read_dynamic_pose` copies a dynamic body's rigid transform into a matching entity after physics advances. Apply visual scale on the prefab child. Advance animation with a clip name on fixed steps, then convert frames to seconds for the presentation layer.

## Persistence and replay

`World::snapshot` lets the application choose row data and translate entity references to snapshot-local `RowId` values. `Snapshot::restore` allocates a new world, then resolves references in a second pass, including cycles. A failed decoder leaves the live world untouched. The application owns resource persistence, validation, file encoding and versioning. A snapshot row number has meaning only within that snapshot.

Ironwood prefixes new matches with the IW11 rules version and uses [IW07 for built-in maps, IW08 for custom points and IW09 for extended scenes](../examples/ironwood/link.rs). All three support replay, resume and local spectator playback. IW08 and IW09 embed a validated layout before the command stream. See [map editing and game development](game-development.md) for the workflow. Its loopback test checks equivalent components in independently allocated worlds. Cross-platform determinism, reconnect and multiplayer rollback remain unverified.

## Verify

```sh
bazel test //crates/xrack-ecs:ecs_test //crates/xrack-game:game_test
bazel test //examples/ironwood:simulation_test
bazel run //examples/ironwood:simulate -- --seed 514 --ticks 1200
bazel run //examples/ironwood:simulate -- --replay /absolute/path/match.iw
bazel run //crates/xrack-game:bench
```

The [CPU benchmark](../crates/xrack-game/bench.rs) checks matching transforms and animation fields before reporting timings. It samples 41 batches after three warmups at 100, 1,000 and 10,000 entities. Each batch advances or projects 20,000 rows across repeated calls. The static case repeatedly checks an unchanged revision. The sparse case moves one percent of the entities and synchronizes the graph. Timings exclude rendering, pathfinding, AI and I/O.

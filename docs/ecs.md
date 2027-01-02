# Rust game simulation with XRack

For an external game, [register a game module](cargo-game.md#register-a-game-module) to share its schema, systems and persistent resources with Studio.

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

Call `run` once per simulation tick. The game decides how to advance time, pause, queue input and record events. [Ironwood's step](../examples/ironwood/battle.rs) runs the lifetime and actor stages of a single schedule on either side of its economy and AI.

## Game loop and plugins

[GameApp](../crates/xrack-game/src/app.rs) owns the world, schedule, host and transform graph. Use `new` for a headless game, `with_host` for a physics host or `from_world` for a decoded map. Install a `Plugin` once per Rust type. Its `build` method adds resources and systems. To register several instances of the same system, use separate system names in one plugin.

```rust
use std::time::Duration;
use xrack_ecs::{Component, Reflect, Registry, Schedule, World};
use xrack_game::{FixedTime, GameApp, Plugin, transform::{LocalTransform, GlobalTransform}};

#[derive(Component, Reflect, Clone, Default)]
struct Motion {
    #[inspect(min = -8, max = 8)]
    speed: i32,
    #[inspect(read_only)]
    owner: u32,
}

struct Movement;
impl Plugin for Movement {
    fn build(self, _: &mut World, schedule: &mut Schedule) {
        schedule.add("move", &[], |w, _| {
            let Some(dt) = w.resource::<FixedTime>().map(|t| t.delta.as_secs_f64()) else { return };
            let ids: Vec<_> = w.ordered::<Motion>().map(|(id, m)| (id, m.speed)).collect();
            for (id, speed) in ids {
                if let Some(t) = w.get_mut::<LocalTransform>(id) {
                    let p = t.0.origin();
                    *t = LocalTransform::at(p.x + f64::from(speed) * dt, p.y, p.z);
                }
            }
        });
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = GameApp::new(Duration::from_millis(20))?;
    app.add_plugin(Movement)?;
    let actor = app.world.spawn((LocalTransform::default(), Motion::default()));
    let mut registry = Registry::default();
    registry.register::<Motion>("Motion")?;
    registry.write(&mut app.world, actor, "Motion", "speed", "5")?;
    let data = registry.capture(&app.world, actor);
    assert_eq!(data["Motion"]["speed"], "5");
    assert!(!data["Motion"].contains_key("owner"));
    let frame = app.advance(Duration::from_millis(30))?;
    assert_eq!(frame.steps, 1);
    let pose = app.world.get::<GlobalTransform>(actor).ok_or("missing pose")?;
    assert!((pose.sample(app.time().tick, frame.alpha).origin().x - 0.05).abs() < 1e-8);
    Ok(())
}
```

Use `advance` with elapsed time or `step` once per fixed clock event. Avoid feeding both sources into one world. The default catch-up limit is eight steps. Excess whole steps are reported as `Advance::dropped` and the fractional remainder supplies render interpolation. Pause skips elapsed time. Explicit single steps still run while paused. The schedule is validated before the first system. A host failure can occur after systems have run, so restart from a known snapshot before publishing more authoritative frames.

The [transform graph](../crates/xrack-game/src/transform.rs) propagates parent changes to descendants, including through grouping nodes without a local transform. Use `reparent_preserving_world` to keep the world pose. A singular destination parent is rejected. `SceneFrame::interpolated` samples the last pair of committed poses. Rotation uses quaternion interpolation for decomposable transforms. Sheared matrices use coefficient interpolation.

[PhysicsBridge](../crates/xrack-game/src/physics/mod.rs) owns the host-local physics world. Attach `Body` and `LocalTransform` to the entity. Physics runs after the Physics stage and before PostUpdate. Dynamic bodies must be roots. Keep unit scale on rigid bodies and use visual children for model scale. The bridge supports spheres, boxes, fixed and spherical joints, kinematic targets, velocity writeback and contact enter/exit events. Removing a body or a referenced entity frees its bindings on the next step. Use `AnimationPlugin` with `Playback` and `AnimationState` to advance clips in PostUpdate.

### Checked component fields

Field reflection is optional. A system looks up a generic component column by `TypeId`. The world downcasts the type-erased column once, and the query then reads typed rows. The schedule also identifies read and write conflicts by type. A component can participate without any field metadata or registry entry.

```rust
use xrack_ecs::{Component, Schedule, World, Write};

struct Counter(u32);
impl Component for Counter {}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new();
    let id = world.spawn((Counter(0),));
    let mut plan = Schedule::new();
    plan.each::<(Write<Counter>,)>("increment", &[], |_, (mut count,), _| count.0 += 1);
    plan.run(&mut world)?;
    assert_eq!(world.get::<Counter>(id).map(|c| c.0), Some(1));
    Ok(())
}
```

Use `#[derive(Component)]` for automatic field descriptions. Add `#[derive(Reflect)]` when the host needs checked access to values by field name. Neither field strings nor `TypeId` are consulted for each row of the typed loop above.

`Reflect` opts a component into field-level access. Register each type under a stable document name. `Registry::properties` lists fields, types and bounds. `#[inspect(skip)]` hides a field from reflection. Read-only fields can be inspected and are omitted from captures. Implement `PropertyValue` to parse additional scalar types. Direct Rust field writes remain under the game's control.

Use `#[inspect(label = "Yaw", min = -360, max = 360, step = 15)]` to describe an integer field. `Registry::inspect_fields` reads a component document or starts at its defaults. `FieldEdit::Set` parses a string, while `FieldEdit::Adjust` invokes the type's checked adjustment. Both return the visible values and the replacement document together. Commit the replacement through the same undo history as a transform edit. Custom types default to a text editor and can implement `PropertyValue::adjusted` to support increments.

`Registry::apply` decodes all listed components from defaults before publishing changes. Unlisted components are retained. A failed decode leaves the world untouched. `WorldMap::set_components` and `WorldMap::instantiate_world` use the same keyed data for Tiled points. See [scene assembly](../crates/xrack-game/src/play/bootstrap.rs) for an example of converting authored world positions into local transforms.

### Validate an authored record

Use `registry.validate_data_detailed(&components)` when a tool needs the component name, rejected field path and `EditError`. For example, a bad nested value may identify `MotionGraph.graph.wires[2].priority`. A missing or incompatible schema tag identifies `$version`. A custom decoder can reject a complete record without attributing the error to one field. Unknown components remain opaque. Validation does not collect inspector rows or rewrite the input. `validate_data` still returns the underlying `EditError` for callers that only need the reason.

### Nested values, lists and component versions

A nested type needs `Reflect` only. A type registered on the world also needs `Component + Default + Clone`. Derive reflection on named or tuple structs and on enums with unit, tuple or named variants. Each enum payload field must implement Default so a new branch can be initialized. Use `#[inspect(name = "...")]` for a stable storage key and `label` for the human-readable text. Changing a label does not change a document. Keep dots, brackets and a leading dollar sign out of field keys.

```rust
use xrack_ecs::{AssetRef, Component, EditError, FieldEdit, Fields, ListEdit, Reflect, Registry, World};

#[derive(Default, Clone, Reflect)]
struct Waypoint {
    #[inspect(label = "X", min = -40, max = 40)]
    x: i32,
    z: i32,
}

#[derive(Default, Clone, Reflect)]
enum Travel {
    #[default]
    #[inspect(name = "loop", label = "Loop")]
    Loop,
    #[inspect(name = "once", label = "Once")]
    Once,
}

#[derive(Default, Clone, Component, Reflect)]
struct Route {
    mode: Travel,
    points: Vec<Waypoint>,
    offsets: [i32; 2],
    mesh: AssetRef,
}

fn main() -> Result<(), EditError> {
    let mut registry = Registry::default();
    registry.register_versioned::<Route>("route", 2)?;
    let fields = Fields::from([("$version".into(), "2".into()), ("mesh".into(), "oak.glb".into())]);
    let edited = registry.edit_fields("route", Some(&fields), &[
        FieldEdit::List("points", ListEdit::Insert(0)),
        FieldEdit::Set("points[0].x", "8"),
        FieldEdit::Set("offsets[1]", "-2"),
        FieldEdit::Set("mode", "once"),
    ])?;
    assert_eq!(edited.stored["$version"], "2");
    let mut world = World::new();
    let id = world.spawn(());
    registry.apply(&mut world, id, &[("route".into(), edited.stored)].into())?;
    registry.patch(&mut world, id, "route", &[FieldEdit::Adjust("points[0].x", 1)])?;
    let saved = registry.capture_checked(&world, id)?;
    assert_eq!(saved["route"]["points[0].x"], "9");
    assert_eq!(saved["route"]["mesh"], "oak.glb");
    Ok(())
}
```

`Registry::properties` describes the top-level schema. Iterate `Inspection::iter` to obtain each concrete path, its metadata and the current text. A fixed array has a fixed number of indexed elements. A vector has a `.len` row followed by indexed children. By default it holds up to 64 elements and supports insert, remove and move. Use `#[inspect(max_items = 256)]` on a vector field to set its own capacity. The length row, loading, resizing and insertion share this bound. Each nested vector keeps its own limit. Scalar bounds such as `max` do not apply to a list. A read-only ancestor locks the full subtree. `AssetRef` stores a logical key, with an empty key representing no override. Resolve it against the host asset database.

Use `edit_fields` for a document and `patch` for an existing live component. Edits are evaluated in order on a temporary value. The first error aborts the entire batch. `apply` constructs replacement components from their defaults. `capture_checked` validates captured data through the registered decoders before returning it. Use it when gameplay can change members directly.

`register` uses schema 1 with an implicit tag. `register_versioned` takes the current positive schema number. For versions above 1, every stored record must include the exact `$version`. `Registry::validate_data` checks known records without rewriting data. `WorldMap::validate_components` also checks generated defaults and prefab definitions.

### Optional values, choices and stable entity references

`Option<T>` stores a boolean at the field path and a child under `.value` only when enabled. The value `false` removes the entire child. A variant selector stores a stable key. Only the active variant contributes fields. For example, `action = follow` exposes `action.follow.0`. Named fields also work, such as `trigger.delay.ticks`. Branch changes use defaults for the new payload. Name the variants explicitly when a rename must preserve existing levels.

```rust
use xrack_ecs::{Component, EditError, EntityRef, FieldEdit, Reflect, Registry, World};

#[derive(Default, Clone, Component, Reflect)]
struct Speed(u32);

#[derive(Default, Clone, Reflect)]
enum Action {
    #[default]
    Idle,
    #[inspect(name = "follow", label = "Follow")]
    Follow(EntityRef),
    Wait { ticks: u32 },
}

#[derive(Default, Clone, Component, Reflect)]
struct Agent {
    action: Action,
    deadline: Option<u32>,
}

fn main() -> Result<(), EditError> {
    let mut registry = Registry::default();
    registry.register::<Speed>("Speed")?;
    registry.register::<Agent>("Agent")?;
    registry.require("Agent", "Speed")?;
    assert_eq!(registry.search("deadline"), ["Agent"]);
    let mut world = World::new();
    let id = world.spawn(());
    registry.attach(&mut world, id, "Agent")?;
    registry.patch(&mut world, id, "Agent", &[
        FieldEdit::Set("action", "follow"),
        FieldEdit::Set("action.follow.0", "11"),
        FieldEdit::Set("deadline", "true"),
        FieldEdit::Set("deadline.value", "120"),
    ])?;
    let view = registry.inspect_live(&world, id, "Agent")?;
    assert_eq!(view.stored["deadline.value"], "120");
    assert!(world.has::<Speed>(id));
    assert_eq!(registry.remove(&mut world, id, "Speed"), Err(EditError::RequiredComponent));
    Ok(())
}
```

`Registry::require` checks both names and rejects cycles. Attaching by name adds missing requirements without overwriting existing values. For documents use `attach_data` and `detach_data`. Direct low-level World operations remain the responsibility of the game. `search` matches component names and top-level field names, labels and types. `inspect_live` reads a live component including read-only fields.

An `EntityRef` is a Tiled object ID. Zero means unassigned. Resolve it with `ObjectLayer::resolve` in the owning world. Nonzero references to missing objects fail before instantiation. Use `WorldMap::capture_registered` and `apply_registered` for prefabs containing these references. Internal links follow the corresponding member of each copy, while external links keep their original IDs. Use `resolved_defaults` to show the inherited values for the current instance.

### Typed methods, queries and signals

Register each callable explicitly. `Registry::register_method` operates on
a detached component copy. A failed argument, result or schema check leaves
the last accepted receiver intact. Use `register_query` for read-only access
to that same tentative state. A query takes `&T` and has no writeback. Neither
form should perform external effects during preview. `register_event` maps
current ECS events to the component on one exact entity generation.

The [callable registry](../crates/xrack-ecs/src/reflect/calls.rs) accepts
zero to four arguments and an optional result. Studio actor events accept up to two parameters. Types are `i64`, finite `f64`,
`bool`, finite `[f64; 3]` and `String`. `Scalar::Text` owns its string.
Borrow a scalar or clone it when keeping an event argument. Method and
signal text crossing the actor or IPC boundary supports at most 1,024
UTF-8 bytes and excludes the zero byte. The actor graph subset supports
short string literals, comparisons, conditional selection and registered
calls. Its host checks the typed program for string concatenation before
execution to avoid unbounded growth. Use [an actor](../examples/game-editor/samples/clips.xr)
or [a Rust module](../examples/game-editor/README.md#registering-a-plugin-interface)
to exercise the same signatures.

## Storage and ordering

- Every entity has a world identity, a slot and a generation. Despawn, clear and match restart invalidate old handles. `try_spawn` rejects duplicate types before allocating. Tuple bundles support zero through eight components. Use `insert` to attach additional types.
- Each component type owns a sparse index and packed values. `query`, `join`, `without` and `join_mut` iterate packed rows. Removal can move the last row. Use `entities` or `ordered` for creation order. `lookup` resolves one column once for repeated reads.
- Use `get_two_mut` for two different entities in one column. Use `get_pair_mut` for two different columns on one entity. Invalid or overlapping borrows return `None`. A mutable join of identical types yields no rows.
- Save a cursor with `revision()`. `added` and `changed` report live rows since that cursor. The original mutable getters and iterators mark returned rows changed. `structure_changed` covers removals, additions and world replacement. For one component type, `membership_changed::<T>` checks additions and removals, and `component_changed::<T>` also checks writes. Both include world replacement. Cursors track components and entity lifetimes only.
- Components and resources require `Send + Sync + 'static`. Keep UI signals, `Rc` handles, scene scopes and physics worlds on their host thread. `inspect` returns sorted component names and declared struct fields for tooling. `#[ecs(skip)]` omits a field from this metadata. Its value still lives in the component.

## Typed systems

Use `Schedule::each` when a system visits the same combination of components on many entities. Use `Schedule::add` when it needs to change the world directly, or `Schedule::read` for a shared world and deferred commands. Exclusive systems can capture mutable state. A schedule and its captured state belong to the simulation that owns it.

This example runs two independent updates followed by an event subscriber. The movement and heat systems both read the speed. Their writes go to disjoint columns.

```rust
use xrack_ecs::{Component, Entity, Execution, Read, Schedule, System, World, Write};

#[derive(Component)]
struct Position(i32);
#[derive(Component)]
struct Speed(i32);
#[derive(Component)]
struct Heat(i32);
#[derive(Component)]
struct Stopped;

struct Arrived(Entity);

fn main() -> Result<(), xrack_ecs::ScheduleError> {
    let mut world = World::new();
    let actor = world.spawn((Position(3), Speed(2), Heat(0)));
    let mut step = Schedule::new();
    step.set_execution(Execution::Parallel);
    step.each::<(Write<Position>, Read<Speed>)>(
        "movement", &[], |id, (mut pos, speed), out| {
            pos.0 += speed.0;
            if pos.0 >= 5 {
                out.send(Arrived(id));
            }
        },
    );
    step.each::<(Write<Heat>, Read<Speed>)>(
        "engine", &[], |_, (mut heat, speed), _| heat.0 += speed.0,
    );
    step.system(
        "stop", &["movement"],
        System::on::<Arrived>(|_, event, out| {
            out.insert(event.0, Stopped);
            out.remove::<Speed>(event.0);
        }).run_if(|w| !w.is_empty()),
    );

    assert_eq!(step.batches()?[0].systems, ["movement", "engine"]);
    world.advance_events();
    step.run(&mut world)?;
    assert!(world.has::<Stopped>(actor));
    assert_eq!(world.get::<Heat>(actor).map(|h| h.0), Some(2));
    Ok(())
}
```

[Queries](../crates/xrack-ecs/src/query/mod.rs) accept tuples of one to eight distinct component types. The first term is a required `Read<T>`, `Write<T>`, `Changed<T>` or `Added<T>`. Its packed column defines the callback order. A join can instead scan a smaller required column and sort its matching positions back into lead-column order. Each additional column is resolved once, then indexed by the full entity handle. A repeated type fails validation before execution. For a one-off query use `world.for_each::<Q>(...)` or `world.for_each_read::<Q>(...)`. The latter accepts only shared terms. Both return the number of matches or a duplicate-component error.

| Term | Row value | Match rule |
| --- | --- | --- |
| `Read<T>` | `&T` | T must be present |
| `Changed<T>` | `&T` | T was added or written since the system last ran |
| `Added<T>` | `&T` | T was newly inserted since the system last ran |
| `Write<T>` | `Mut<'_, T>` | T must be present |
| `Optional<T>` | `Option<&T>` | All rows |
| `With<T>` | `()` | T must be present |
| `Without<T>` | `()` | T must be absent |

`Mut` records a write on mutable dereference. Inspecting a value through a shared borrow leaves the row unchanged. For comparable components, `set_if_neq` replaces the value only when it differs. A write-capable query can advance the global revision even if no row changes. Use `component_changed::<T>` to check a particular column.

### Updating derived state

`run_if_changed::<T>()` gates the entire system. To update only matching
rows, put `Changed<T>` directly in the tuple where a read would go. The
term returns the component, so a second `Read<T>` would be a duplicate.

```rust
schedule.each::<(Write<Label>, Changed<Score>)>(
    "refresh-score", &[], |_, (mut label, score), _| {
        label.set_if_neq(Label(score.0.to_string()));
    },
);
```

Each system has its own cursor. A skipped run keeps it. An initial run or a
replacement world considers all live rows. Replacing an existing component
is a write. Removing it and inserting it again counts as an addition. A
removed row cannot be returned. Use `membership_changed` to reconcile a
selection containing deleted rows. The filter tracks the named input, so
adding a new output alone does not retrigger a previously seen input.

A quiet input rejects the whole query using a column stamp. A partial
update still scans revision stamps or a smaller required column. A full
rewrite can stream the ordinary packed join. Direct callers can pass a
`world.revision()` cursor to `for_each_since` and `for_each_read_since`.
Without a cursor all matching live inputs are visible.

Resources have a separate clock. Use `world.resource_revision()` with
`world.resource_changed::<ScoreBoard>(cursor)`, or attach
`run_if_resource_changed::<ScoreBoard>()` to a system. A successful
`resource_mut` borrow counts as a write. `set_resource_if_neq` suppresses
equal values. A resource update does not advance the component cursor.

### Composing filters and borrowing multiple queries

Use a tuple for intersection, `Or<(A, B)>` for alternatives and `Not<F>`
for negation. A filter can inspect the same component a query writes.
Mutable filtered traversals select matching lead positions before the
first write. A separate revision filter in the data tuple intersects that
selection. `Changed<T>` includes additions. A missing component fails both
`Changed<T>` and `Added<T>`.

```rust
use xrack_ecs::{Added, Changed, Not, Or, With, Without, Write};

type VisibleChange = (Or<(Added<Selected>, Changed<Health>)>, Not<With<Hidden>>);
world.for_each_filtered_since::<(Write<Label>,), VisibleChange>(
    cursor, |id, (mut label,)| label.mark_dirty(id),
)?;
```

`System::each_filtered` owns a cursor. A skipped invocation preserves it.
`System::query_set` scopes multiple traversals to one callback. For typed
resource injection, use `System::params` with up to eight entries. Missing
resources skip the entire system. A successful `ResMut` injection advances
the resource stamp. Registering the same resource twice is an error.
`Local<T>` is initialized once per system and persists between runs.

```rust
type Inputs = (Res<Limit>, ResMut<Report>, Local<u32>);
let update = System::params::<Inputs>(|(limit, report, ticks), queries, _| {
    *ticks += 1;
    let updated = queries.filtered::<(Write<Battery>,), With<Reserve>>(
        |_, (mut battery,)| battery.0 = limit.0.min(battery.0 + 1),
    );
    if let Ok(rows) = updated { report.changed = rows; }
    let mut total = 0;
    let read = queries.read::<(Read<Battery>,)>(|_, (b,)| total += b.0);
    if read.is_ok() { report.total = total; }
})?;
schedule.system("report", &[], update);
```

Each callback finishes borrowing its rows before the next query begins.
Overlapping accesses are therefore allowed in sequence. Dynamic query sets
(`System::params` and `System::query_set`) run exclusively. When the row
type is known, declare it alongside the resources so the scheduler can
check both kinds of access before launching workers.

```rust
let audit = System::params_for::<(Res<Limit>, ResMut<Report>), (Read<Battery>,)>(
    |(limit, report), rows, _| {
        report.total = 0;
        rows.for_each(|_, (battery,)| report.total += battery.0.min(limit.0));
    },
)?;
schedule.system("audit", &[], audit);
```

`QueryView::for_each` consumes one view. The callback runs once per enabled
invocation, including when no rows match. Use `System::resources::<P>`
for a callback with just the injected tuple and commands. Readers of the
same resource may overlap. A writer waits for prior readers and writers of
that resource. Locals belong to each system. These systems use the ordinary
column scheduler, so two writes to the same component still serialize here.
Missing resources preserve the change cursor. A worker panic restores
ownership of columns and resources, keeps direct writes and drops unpublished
commands. Use deferred commands for structural edits. See [the external host test](../examples/game-plugin/tests/host.rs)
and [resource injection](../crates/xrack-ecs/src/params.rs).

### Scheduling a system with several queries

When a callback has several known traversals, declare a tuple with
`System::queries::<Steps>` or use `System::params_for_queries` for resource
injection. For example, a recharge system can first update batteries with a
reserve, then include all batteries in a report.

```rust
type Steps = ((Write<Battery>, Read<Reserve>), (Read<Battery>,));
let charge = System::params_for_queries::<(ResMut<Report>,), Steps>(
    |(report,), mut steps, _| {
        steps.first().for_each(|_, (mut battery, reserve)| battery.0 += reserve.0);
        report.total = 0;
        steps.second().for_each(|_, (battery,)| report.total += battery.0);
    },
)?;
schedule.system("charge", &[], charge);
```

A tuple supports one to eight queries. Each view borrows the set until
its traversal finishes. Calling a view again observes the latest values.
All views use the system's previous successful invocation as the change
cursor. The total row count includes repeat visits and each nonempty
traversal contributes one row batch.

The planner merges access by component type. Any write reserves the
column for this system. A separate system that only reads `Reserve` can
overlap the example, while a reader of `Battery` must wait. Each view
retains its own layout, filters and original tuple order. Repeated terms
within one query are rejected at registration.

### Choosing queries at runtime

If the set of possible columns is known, declare that upper bound with
`System::queries` or `System::params_for_queries`. Use `try_each` on the
views to choose subsets at runtime, including different tuple orders and
presence tests. A declaration reserves access to component types. Its
filters do not restrict which entities the callback may select.

```rust
type Access = ((Write<Battery>, Read<Reserve>),);
let update = System::queries::<Access>(|mut views, _| {
    let result = views.try_each::<(Read<Reserve>, Write<Battery>)>(
        |_, (rate, mut level)| level.0 += rate.0,
    );
    if let Err(error) = result { eprintln!("{error}"); }
})?;
```

The scheduler can run this system alongside other readers of `Reserve`.
A write to `Reserve`, an undeclared component or a duplicate term returns
a `QueryAccessError` before visiting any rows. Serial and parallel modes
apply the same checks. The scheduler reserves the declared access for
the whole invocation even if a branch skips a query.

If even the column set depends on earlier results, use `System::query_set`
or `System::params`. These callbacks retain exclusive access to the world.
Immediate `read`, `each` and `filtered` calls still complete in sequence.
There are two ways to run parallel work inside the callback.

* `set.par_each::<Q>(commands, callback)` splits a large row traversal.
  The callback may borrow local inputs. Use `par_each_with` to tune chunk
  size. Both return the number of matching rows.
* `set.run_batch(&mut batch, commands)` runs a chosen list of queries through
  the regular conflict planner. Build the list after selecting a branch or
  keep a `QueryBatch` across invocations to reuse the plan.

```rust
let mut batch = QueryBatch::new();
batch.each::<(Write<Health>,)>("heal", |_, (mut hp,), _| hp.0 += 1);
batch.each::<(Write<Position>, Read<Speed>)>(
    "move", |_, (mut p, speed), _| p.0 += speed.0,
);
let mut schedule = Schedule::new();
schedule.set_execution(Execution::Parallel);
schedule.system("tick", &[], System::query_set(move |set, commands| {
    if let Err(error) = set.run_batch(&mut batch, commands) {
        eprintln!("{error}");
    }
}));
```

A batch inherits the enclosing execution mode, runtime and CPU budget.
All change predicates use the enclosing callback's last successful run.
Direct writes are visible when a traversal or batch returns. Spawns,
removals and events wait for the enclosing wave to succeed. A panic keeps
direct writes and their stamps and discards unpublished commands. Use
`batch.set_profiling(true)` and `batch.timings()` for individual workers.
See the [plugin test](../examples/game-plugin/tests/host.rs) and
[dynamic query tests](../crates/xrack-ecs/src/schedule/dynamic_tests.rs).

### Sparse joins and row parallelism

`world.query_plan::<(Read<Position>, With<Enemy>)>()?` reports the
zero-based driver column, lead row count and number of candidates. Only
required terms can drive a join. A missing required column produces no
matches. The planner revisits live counts on each run and keeps the lead
scan unless a secondary column is at most one quarter as large. Row
order remains stable across changes of driver and entity-slot recycling.

On native targets the scheduler automatically prepares large ordinary
`each` queries as well as `par_each` queries. This includes all-read
tuples and systems with a single write. The default threshold is 8,192
rows in the leading column. A custom batching strategy changes the
threshold. The same layout is prepared for serial runs of these systems.
Revision filters keep their own selection path. Structural commands are
coalesced at wave boundaries, including after removal, reinsertion or
entity-slot reuse. The scheduler collects requested columns for a wave
before building a layout. Call `schedule.prepare(&mut world)?` after
loading the scene to prepare all eligible stages together. This validates
dependencies and flushes pending structural edits without evaluating
conditions, invoking systems or advancing change cursors. Explicit sparse
exclusions and the automatic packing threshold still apply. During the
initial build a column that covers the world in increasing generation
order supplies the entity order directly. Other worlds use the creation
list. A native parallel schedule can distribute initial packing over the
shared pool when at least two columns have 65,536 or more rows. All column
jobs finish before the new layout becomes visible.

For example, soldiers have position, velocity and health. Buildings have
position and health. Obstacles have only position. The following direct
query visits the ranges where both position and velocity are present.

```rust
type Moving = (Read<Position>, Read<Velocity>);
let plan = world.prepare_query::<Moving>()?;
let count = world.for_each_read::<Moving>(|id, (position, velocity)| {
    inspect_motion(id, position, velocity);
})?;
```

`prepare_query` can build the initial layout at load time. A shared
`for_each_read` reuses published ranges without changing the world.
`query_plan` reports a snapshot of the current strategy. When
`dense_runs` is `Some(n)`, the engine walks n matching runs and indexes
each column using its own offset. The typed traversal opens a slice for
each participating column once per run. Missing optional terms yield `None`.
A sparse or invalidated input keeps the ordinary join available.
See [range selection](../crates/xrack-ecs/src/query/plan.rs).

A structural change first invalidates the affected physical ranges. Until
the next scheduler boundary, ordinary lookups and sparse joins remain valid.
Call `world.flush_archetypes()` to publish edits outside a schedule. The
layout folds insertions and removals into each touched entity's previous
signature in edit order. Retiring a generation drops its pending edits.
Only matching generations can reuse a slot's saved location. The returned
`MigrationStats` records reclassified entities, realigned columns and row
positions inspected. For an existing group, a single insertion or removal
can follow a cached transition. The first lookup records both directions
when both groups remain live. Each source retains up to eight neighbors.
Retiring a group invalidates its incoming edges by generation and clears
its outgoing edges. Rebuilding the layout starts with empty caches.
Multiple edits to the same entity use the full ordered fold, so a canceled
edit cannot install an intermediate transition. Compare
`transition_hits` and `transition_misses` for single-key edits from a
live group. Initial spawns, retirements and multi-edit folds are excluded.

Each live archetype table holds its signature, entity order and common
rotation. Component values stay in their typed columns. Each column keeps
an ordered index of the tables that contain it. Retiring a table removes
all index entries before its number is reused. During repair the layout
merges each affected index with the column's previous ranges.
`MigrationStats::inspected_runs` counts column/table intersections checked
for alignment, while `inspected_rows` counts individual row positions.

Unmoved runs can keep their existing prefix. When all columns of a run shift by the same amount, the layout
rotates their common row mapping. The overlap stays in place. Divergent
offsets or table membership changes can still require a linear pass. Adding more dense column types can also
require a complete layout build. Budget for this during loading.

For explicit control, use `world.pack_archetypes(&[TypeId::of::<Temporary>()])`
with `std::any::TypeId`. Listed volatile types stay sparse during subsequent
migrations. Use `world.set_auto_packing(false)` before scheduling to opt out.
Packing can change the packed row order. Entity IDs, creation order and
component write stamps are preserved. Use `world.entities()` when creation
order matters. `dense_pairs::<A, B>()` exposes matching contiguous slices.
`join` uses them automatically. The diagnostic `archetype_index_bytes`
includes the retained row and signature indices.

Use row parallelism for expensive work on independent rows.

```rust
schedule.set_execution(Execution::Parallel);
schedule.par_each::<(Write<Position>, Read<Velocity>)>(
    "move", &[], |_, (mut p, v), _| p.x += v.x,
);
```

Place all writes first. A tuple accepts one to eight writable columns with
up to eight total terms including shared reads and filters. Callbacks must
be independent of other rows. Mutable ranges must share an archetype or
have identical entity order. Permuted sparse writes and multi-write queries
with revision filters keep the safe serial join. A small run can execute
serially even in a large world.
See [the meter module](../examples/game-plugin/meter/src/lib.rs) for a
three-write, two-read example.

```rust
schedule.par_each::<(Write<Energy>, Write<Shield>)>(
    "shield", &[], |_, (mut energy, mut shield), _| {
        if energy.0 > 0 && shield.0 < 100 {
            energy.0 -= 1;
            shield.0 += 1;
        }
    },
);
```

Each chunk owns disjoint mutable slices and a local command buffer. The coordinator
joins them in packed order. A panic preserves direct writes and their
change stamps, and discards unpublished commands. A serial schedule,
a small column, or a query already running beside another system uses
one worker for the query. WebAssembly always runs rows on the caller.

### Parallel systems sharing component columns

```rust
schedule.set_execution(Execution::Parallel);
schedule.each::<(Write<Health>, With<Player>)>(
    "players", &[], |_, (mut h, ()), _| h.0 += 2,
);
schedule.each::<(Write<Health>, Without<Player>)>(
    "others", &[], |_, (mut h, ()), _| h.0 -= 1,
);
```

The planner groups adjacent unconditional systems when each pair has a
column conflict and their structural filters cannot match the same entity.
For example, four systems may write health for the four possible
combinations of player and frozen markers in one batch. Every new member
is checked against all existing members. This includes multiple shared writes,
reordered tuples, optional inputs and nested boolean filters.

```rust
type Team = Or<(With<Player>, With<Frozen>)>;
let left = System::each_filtered::<(Write<Health>, Write<Position>), Team>(
    |_, (mut hp, mut p), _| { hp.0 += 1; p.0 += 2; },
)?;
let right = System::each_filtered::<(Write<Position>, Write<Health>), Not<Team>>(
    |_, (mut p, mut hp), _| { p.0 -= 2; hp.0 -= 1; },
)?;
schedule.system("team", &[], left).system("others", &[], right);
```

Here a frozen nonplayer belongs to `Team`, so replacing `Not<Team>` with
`Without<Player>` would force serial execution. The planner expands
presence tests into alternatives, capped at 64 alternatives and 64 tests
per conjunction. Every left/right pair must disagree on a marker.
Revision filters, unknown predicates and expressions beyond the cap keep
the ordinary execution path. Conditions and explicit dependencies remain
ordering boundaries.

At dispatch, the scheduler checks all physical ranges for overlap before
splitting the columns. Each system visits its own packed order. Deferred
commands publish in registration order. The batch shares the caller and
the helpers granted by the CPU budget. Extra systems share workers.
An empty group can coexist with two or more active groups. Unavailable
ranges, unpacked columns or an exhausted helper budget fall back to
ordinary execution. Check
`SystemTiming::worker` for actual placement. Single-system and direct
filtered queries also reuse published ranges for structural filters.
An edited marker falls back to entity checks until its ranges are current.
See [the scoped executor](../crates/xrack-ecs/src/disjoint.rs).

### Shared CPU budget

Tokio system batches, owned CPU jobs and borrowed row tasks share a
nonblocking helper budget. For an explicit limit, construct
`ComputeBudget::new(std::num::NonZeroUsize::new(4).unwrap())` and call
`budget.run(|| schedule.run(&mut world))`. Clones share their helper
allowance. A four-participant limit makes three helpers available, plus
the caller. A concurrent caller always keeps its own thread. A separate
budget creates a separate allowance. Ordinary application I/O, renderer
work and external Tokio tasks do not consume these permits.

The native process shares one lazy Rayon Core pool for borrowed row slices.
The caller participates and at most seven additional workers persist across
frames. To pay initialization cost on a loading screen call
`xrack_ecs::warm_up_row_pool()`. A single-core host or pool creation failure
uses the caller alone. The schedule's Tokio handle controls system-level
jobs. Row jobs can borrow the packed columns until their scope returns.
Avoid blocking on another row inside a callback.

For a single writable column and shared inputs, each packed worker
opens the matching shared slices at its own physical offset before
visiting rows. Optional inputs remain absent for the entire run when
the signature omits them. Sparse traversals split by candidate count.
Both paths merge commands and revision stamps in chunk order.

The default minimum batch size is 4,096 candidates. Below 8,192 the query
stays on the caller. For large row queries with the entire
worker pool available, the default strategy reserves a full share for
the caller and splits the remaining rows into smaller jobs. This lets
workers pick up more work as they finish. An explicit `batches_per_thread`
keeps the requested policy, including a limit of one. Per-task counters
and revision stamps occupy separate cache lines on native builds.
Component rows retain their usual size. Sorted candidate indices divide
the work even when all active entities cluster at the start of a column.

```rust
let policy = xrack_ecs::BatchingStrategy::default()
    .min_batch_size(1024)
    .batches_per_thread(2);
schedule.par_each_with::<(Write<Pose>, Read<Motion>)>(
    "integrate", &[], policy, |_, (mut pose, motion), _| pose.integrate(motion),
);
```

Enable `set_profiling(true)` and inspect `SystemTiming::row_batches` for
the number of scheduled slices. A worker can process several slices.
The engine and Studio append the same count as `row_batches` in
`systems.csv`. The engine's `batch` column identifies a group of systems
scheduled together.
See the [row benchmark](../benchmarks/runtime/ecs_rows.rs) for serial,
parallel, clustered and change-filtered examples.

Use `bazel run --config=fast-ui //crates/xrack-game:bench -- --schedule`
to compare a 100,000-row scan with a 2,000-row driver and to compare a
CPU-heavy system with identical serial and parallel outputs.

## Scheduling and events

The [scheduler](../crates/xrack-ecs/src/schedule/mod.rs) validates names, dependencies, cycles and query access before invoking a system. Adding a system or changing execution mode invalidates the plan. `batches()` shows system names in execution order, grouped by zero-based wave number and eligibility for parallel execution.

- Dependencies separate waves. Within a wave, direct writes are visible to later conflicting systems. Commands publish **only at the end of the wave**, in registration and then submission order. Use an explicit dependency to observe deferred changes.
- Serial execution is the default. In parallel mode the scheduler places unconditional typed queries at the earliest depth allowed by read/write conflicts. Independent queries can pass an unrelated conflict. Conditions, exclusive systems and whole-world access bound the search. Consecutive whole-world readers can share a batch. Each explicit dependency still waits for the preceding wave to publish its commands.
- Systems with a whole-world writer, event cursor or `run_if` condition run individually. Chained predicates short-circuit in order. A skipped node still satisfies its graph dependencies. Use `System::read(...).run_if_changed::<Position>()` to refresh a cache on the first run, on world replacement and after position writes, additions or removals. Each system saves its own cursor after running. An additional false condition preserves pending changes. A panic can leave direct writes in place. Keep external side effects out of workers.

[Events](../crates/xrack-ecs/src/events.rs) are typed Rust values local to one world. `world.send(event)` publishes immediately. `commands.send(event)` defers publication. Each `Schedule::on::<T>` subscriber has an independent reader. A subscriber may defer additional edits or events. Use `world.current_events::<T>()` for the current step's slice, such as the completed recruits in Ironwood.

Call **`world.advance_events()` once per simulation step** before publishing that step's input. The world retains the current and previous steps. A schedule never rotates the streams itself, so multiple schedules can share a step. Without rotation, events accumulate. Use `EventReader::<T>::default()` for retained events or `EventReader::from_now(&world)` for future ones. `read` advances only over yielded items. Check `missed` before reading if a consumer can skip multiple steps. Switching worlds resets reader positions. A snapshot or command recording must separately describe any persistent state.

## Stages, system sets and timing

`Schedule::run` applies the ordered stages `Input`, `PreUpdate`, `Update`, `Physics`, `PostUpdate` and `Extract`. Systems without a stage or set belong to `Update`. Each stage publishes its commands before the next one starts. The host can use `run_stage` to interleave its own work. In that case the host runs prerequisite stages first. Even a single-stage call validates the entire graph before running any system.

A `SystemSet` owns a stage, optional predecessor sets and an optional `run_if` predicate. Members inherit their set's stage. The last `in_set` or `in_stage` call determines membership. The set predicate is sampled once before its first member. Members still obey their individual predicates and system edges. An empty set passes through its predecessor edges. Duplicate names, unknown sets, cycles and dependencies on later stages fail validation.

```rust
use xrack_ecs::{Execution, Schedule, Stage, System, SystemSet, World};

fn main() -> Result<(), xrack_ecs::ScheduleError> {
    let mut sim = Schedule::new();
    sim.set_execution(Execution::Parallel);
    sim.configure_set(SystemSet::new("movement", Stage::Physics));
    sim.configure_set(SystemSet::new("contacts", Stage::Physics).after("movement"));
    sim.system("spawn", &[], System::read(|_, out| out.spawn(())).in_set("movement"));
    sim.system("collide", &[], System::read(|world, _| {
        assert_eq!(world.len(), 1);
    }).in_set("contacts"));

    let mut world = World::new();
    sim.set_profiling(true);
    sim.run_stage(Stage::Physics, &mut world)?;
    assert_eq!(sim.dependencies("collide"), Some(["spawn"].as_slice()));
    assert_eq!(sim.timings()[0].commands, 1);
    Ok(())
}
```

`batches()` exposes stages, waves and parallel groups. `dependencies(name)` returns the validated explicit and expanded set dependencies. Stage order is implicit. `set_profiling(true)` collects elapsed wall time, matching row count for typed queries, deferred command count and skip status. `run` replaces all timings. `run_stage` replaces only that stage's samples. Disabling profiling releases the samples and avoids per-system clock reads. Parallel durations can overlap. Commands applied after a wave and host rendering cost are outside those measurements.

Use **F7** in a local Ironwood match to sample live ECS steps. Profiling commands stay out of recorded input.

### Tokio execution

System-level parallelism uses the Tokio blocking pool on native platforms. The selection order is an explicit `schedule.set_runtime(Some(handle))`, the currently entered Tokio runtime, then one lazily initialized process-wide runtime for standalone games. Pass `None` to remove the override. The standalone runtime uses only its blocking pool, capped by the available parallelism with a 120-second idle timeout. It provides no background reactor for application futures. Serial schedules create no runtime. WebAssembly falls back to serial execution.

`run` remains synchronous. The caller processes a chunk and can take pending work when workers are saturated or shutting down. Keep callbacks independent of other callbacks in the batch. For a responsive UI, move the owning simulation to a host worker and publish an immutable scene frame to the UI thread. Keep UI objects on their owning thread. Avoid blocking waits for work on the same runtime inside a system.

Typed jobs transfer ownership of the matching column boxes without cloning component values. Readers may share a column. Whole-world readers share an immutable world for the batch. The coordinator recovers the original storage before propagating a callback panic and merges successful command buffers in registration order. Prefer serial execution for small batches and measure both modes using the same workload.


### Temporary entities

```rust
use xrack_ecs::{Schedule, World};
use xrack_game::gameplay::{Expired, Lifetime};

fn main() -> Result<(), xrack_ecs::ScheduleError> {
    let mut world = World::new();
    let spark = world.spawn((Lifetime::despawn_after(2),));
    let mut tick = Schedule::new();
    tick.system("lifetimes", &[], Lifetime::system());
    for _ in 0..2 {
        world.advance_events();
        tick.run(&mut world)?;
    }
    assert!(!world.contains(spark));
    assert_eq!(world.current_events::<Expired>(), [Expired(spark)]);
    Ok(())
}
```

Use `Lifetime::notify_after` when the game has its own retirement path. An expired component stays at zero and fires only once. Replacing it starts a fresh countdown. Both policies clamp zero to one step. Automatic despawn can make the handle in `Expired` stale by the time subscribers run.

Ironwood rotates streams after its pause check. It processes summon expiry before income and AI. Effects, queued orders, route resets and training run after camp decisions. The game then moves actors in creation order, sorts completed training events by producer ID and checks exit clearance using the final positions. This preserves ordering across packed-column removals.


### Entity trees and reusable blueprints

The [world hierarchy](../crates/xrack-ecs/src/hierarchy.rs) checks complete entity handles and rejects cycles. Use `spawn_child`, `set_parent`, `parent` and `children` to navigate or edit it. `set_parents` validates the target forest before changing any link. This permits swapping a root with a descendant in one edit. Direct children appear in creation order. Ordinary despawn makes children roots. `despawn_recursive` retires all descendants before their parents using an iterative traversal. These are ownership links. The host decides how to propagate transforms.

```rust
use xrack_ecs::{Component, EntityPrefab, World};

#[derive(Clone, Component)]
struct Health(u32);

fn main() -> Result<(), xrack_ecs::DuplicateComponent> {
    let tower = EntityPrefab::new((Health(300),))?
        .with_child(EntityPrefab::new((Health(40),))?);
    let mut world = World::new();
    let first = tower.instantiate(&mut world);
    let second = tower.instantiate(&mut world);
    assert_eq!(world.despawn_recursive(first), 2);
    let child = world.children(second)[0];
    assert_eq!(world.get::<Health>(child).map(|v| v.0), Some(40));
    Ok(())
}
```

`EntityPrefab` clones a heterogeneous tree of Rust bundles. Application-defined entity references inside those bundles retain their original values. For an authored map, `ObjectLayer::sync` resolves all placement IDs before attaching parents, so replacing a parent's class preserves its surviving children. Inspect `MapChanges::reparented` alongside spawned, retired and moved objects.

## Keyed state replication

Use [StateFrame](../crates/xrack-game/src/replication.rs) for a projection that will travel over a stream. Attach a stable `NetId` to each replicated object and choose the component data visible to that receiver. Include parents of visible children. Each sender owns its stream ID, schema and tick sequence. Use a fresh stream ID for a new match, schema or timeline. Never assign a different state to an existing stream/tick pair or recycle a key within a stream.

```rust
use xrack_ecs::World;
use xrack_game::{
    map::Placement,
    replication::{NetId, Replica, StateFrame},
};

fn main() -> std::io::Result<()> {
    let mut server = World::new();
    let id = server.spawn((NetId(7), Placement {
        id: 7, kind: "tower".into(), at: [12, 8],
    }));
    let capture = |w: &World, tick| {
        StateFrame::capture(w, 42, tick, |e| w.get::<Placement>(e).cloned())
    };
    let base = capture(&server, 10)?;
    let mut wire = Vec::new();
    base.write_to(&mut wire, None)?;
    if let Some(p) = server.get_mut::<Placement>(id) {
        p.at[0] += 3;
    }
    capture(&server, 11)?.write_to(&mut wire, Some(&base))?;

    let mut input = wire.as_slice();
    let mut state = StateFrame::<Placement>::read_from(&mut input)?;
    let mut client = World::new();
    let mut mirror = Replica::default();
    mirror.sync(&mut client, &state)?;
    let before = mirror.entity(NetId(7));
    state.apply_delta(&mut input)?;
    mirror.sync(&mut client, &state)?;
    assert_eq!(mirror.entity(NetId(7)), before);
    assert_eq!(state.get(NetId(7)).map(|v| v.at), Some([15, 8]));
    Ok(())
}
```

Frames use a little-endian byte length followed by versioned JSON. Each payload is capped at 4 MiB and a frame supports at most 65,536 entities. A delta contains changed or new rows and deleted keys. The receiver checks version, stream, base tick, ordering, duplicate edits and final parent links before applying a delta. On a gap, fetch a fresh full frame. The caller handles transport, timeouts, acknowledgements, authentication and game-specific validation. The standard Read/Write methods are synchronous. Use a blocking worker for a blocking socket. The loopback test transfers a real prefab tree, one detached child and a deletion over TCP.

`Replica<T>` maintains a mapping into one destination world. Keep the mirror and world together, and call `clear` before moving to another world. Surviving keys keep their entities and other local components. Full capture and diff scan the projection. The wire data and component writes are incremental. Ironwood continues using its command-based protocol for deterministic gameplay.


## Server inputs and client correction

[AuthoritativeServer](../crates/xrack-game/src/network/mod.rs) wraps a `GameApp`. Bind peer IDs to connections in the host. Submit at most one validated input batch per registered peer per tick. The server rejects old, duplicate, out-of-window and wrong-stream batches. Leaving clears that peer's future inputs. Each step makes `Inputs<I>` available in peer ID order, including an empty map on idle ticks. Select visible payloads with `snapshot` and send `StateFrame` packets over the host transport.

`Prediction<S, I>` keeps a bounded history for one selected `NetId`. Use a complete frame to initialize, `predict` to save local steps and `reconcile` for an authoritative correction. A mismatch replaces the confirmed state and replays only newer inputs. On `HistoryExpired`, request a fresh authoritative snapshot and recreate the predictor. Keep the replay callback deterministic and free of external side effects. Include all state that affects the predicted object in `S`. The existing Ironwood room continues to use its own command protocol.

### Recovering a deterministic room

`VerifiedSteps<S, C>` stores an independent checkpoint and a bounded journal of confirmed commands. Provide a deterministic simulation function and an independent `Clone` of the state. Each tick compares the result to the supplied digest. A mismatch triggers one replay from the last checkpoint. Every intermediate result must agree. On another mismatch the caller must stop or fetch authoritative state. The journal does not supply authentication or network transport.

The [Ironwood room](../examples/ironwood/room.rs) checkpoints every 32 steps. Its [battle copy](../examples/ironwood/battle.rs) creates a fresh ECS world in creation order and remaps orders, targeting, selections and control groups. The client applies unconfirmed input only to a short-lived copy for display. Acknowledgements contain the host tick assigned to an input batch. Until that tick is applied, the client retains that batch for display. Resent batches retain their original acknowledgement.

## Scene lifetime

Use [SceneFrame](../crates/xrack-game/src/lib.rs) to transfer a complete projection. `extract` reads `Instance3D<K>` and optional `AnimationState`. `project` accepts a visibility predicate and a custom pose mapping. Ironwood consumes those rows directly in its presentation code.

For native scene objects, register a `Prefab3D<T>` per key on a UI-owned `SceneBridge<K, T>`. Apply complete frames with `sync` or call `sync_world` next to the simulation. The latter skips an unchanged world. The change iterator skips unmodified 64-row pages. Each column also retains its last 256 removals. The bridge reconciles a removal against the live generation before retiring a binding. A foreign world, expired history or explicit invalidation requires a complete projection. Writes to unrelated simulation columns do not trigger row scans. For a complete frame, `sync` compares the entire ordered sequence of entity handles and prefab keys before updating bindings in place. Equal counts alone cannot establish identity.

For transfer between threads, capture
`SceneDelta::<Key>::extract(&world, bridge.revision())` with the renderer's
last acknowledged cursor. `bridge.sync_delta(&delta)` returns `None` for a
patch with a different base. Request another delta from the actual cursor
instead of applying patches out of order. Pass `None` to request a full
projection. The native `RenderWorld` also patches optional style, animation
and global transform removals. Changes to visible membership, asset identity
or model membership can still require rebuilding render slots. An ordered
append or removal from the last resident batch can use a [tail update](../crates/xrack/src/engine/render/tails.rs)
when the existing capacity and budget suffice. A middle removal, a change
of asset or a new shard requires ordered reconciliation. The batch checks
both the current and incoming clip times before changing any rows.

For rigid instances sharing one mesh, [InstanceBatches](../crates/xrack-game/src/instances.rs)
projects the same delta directly into paged instance tables. A key names a
draw group. Use a prefab and spatial cell together for large worlds. Keep
one group within `MAX_MESH_INSTANCES` and supply positive-scale transforms
without shear. The bridge validates the entire patch before editing any
group. Animation-only changes update the clip binding without rewriting
the transform table.

```rust
let mut batches = xrack_game::InstanceBatches::<u8>::default();
// Keep batches across ticks. The fleet in this example uses prefab 1.
let changed = batches.sync_world(&world)?;
if changed.contains(&1) {
    ui.set_fleet(batches.table(1).cloned().unwrap_or_default());
}
```

Deleting a group publishes its key so a host can clear the previous table.
After a swap removal, use `slot(entity)` and `entity_at(key, slot)` to
translate current picking IDs. A saved slot number alone can refer to a
different entity in the next revision. The [traffic test](../benchmarks/driving_sim/traffic.rs)
checks the AOT and interpreted image against full geometry and verifies
the Metal transform bytes transferred for sparse writes.

Removing a projected entity, switching its prefab key or filtering it out retires its node and descendants. Keep authoritative gameplay physics separate from a visibility-filtered projection. Attach only scene-owned handles to `node_mut(id)` using `own_body` or `own_joint`. `read_dynamic_pose` copies a dynamic body's rigid transform into a matching entity after physics advances. Apply visual scale on the prefab child. Advance animation with a clip name on fixed steps, then convert frames to seconds for the presentation layer.

## Persistence and replay

[SceneSave](../crates/xrack-game/src/save/mod.rs) persists one fixed-step boundary of a map-backed world. Call `SceneSave::capture` with the unchanged authored map, object layer, live world, registry and `app.time()`. The document records a schema version, the authored source, fixed-step duration, tick, checked registered records, local transforms, linear and angular velocities. The encoded file is limited to 16 MiB. `read` and `restore` validate it before handing back an isolated world and layer. Use `GameApp::resume_world` with the restored time, then reinstall host services and systems.

For a changing roster use `SceneSave::capture_live`. The version 2 format stores both a source document for revision checks and the current scene layout with its own next object ID. The loader also accepts version 1 saves. `capture_resource` and `RestoredScene::restore_resource` opt named Rust resources into persistence. They require `Resource + Reflect + Default`. Restore those resources before scheduling the new world. The studio uses this for simulation counters.

The [spawn pool](../crates/xrack-game/src/spawn.rs) issues a new map key and a new ECS generation for every checkout. It recycles placement storage and allows the ECS to retire its columns. A copy starts with reflected configuration. Initialize transient host-specific components separately. Register `Spawned` in the save registry to recover ownership. Unregistered types, entities outside the object layer, pending events, the free list and physics solver caches remain outside the file. Test continuation under the game's own physics and scheduling rules.

`World::snapshot` lets the application choose row data and translate entity references to snapshot-local `RowId` values. `Snapshot::restore` allocates a new world, then resolves references in a second pass, including cycles. A failed decoder leaves the live world untouched. The application owns resource persistence, validation, file encoding and versioning. A snapshot row number has meaning only within that snapshot. Use `snapshot_tree` to include parent rows. Its restore path resolves forward parent links and rejects missing or cyclic links before calling any component decoder.

Ironwood prefixes new matches with the IW13 rules version and uses [IW07 for built-in maps, IW08 for custom points and IW09 for extended scenes](../examples/ironwood/link.rs). All three support replay, resume and local spectator playback. IW08 and IW09 embed a validated layout before the command stream. See [map editing and game development](game-development.md) for the workflow. Its loopback test checks equivalent components in independently allocated worlds. The [shared room](../examples/ironwood/room.rs) includes loopback reconnection tests. Cross-platform determinism remains unverified. Room recovery covers local divergence that can be repaired from the verified journal.

## Verify

```sh
bazel test //crates/xrack-ecs:ecs_test //crates/xrack-game:game_test
bazel test //examples/ironwood:simulation_test
bazel run //examples/ironwood:simulate -- --seed 514 --ticks 1200
bazel run //examples/ironwood:simulate -- --replay /absolute/path/match.iw
bazel run //crates/xrack-game:bench
```

The [CPU benchmark](../crates/xrack-game/bench.rs) checks matching transforms and animation fields before reporting timings. It samples 41 batches after three warmups at 100, 1,000 and 10,000 entities. The primary batch advances or projects 20,000 rows across repeated calls. The two additional disjoint-column workloads use 2–20 runs per batch and verify all output values for both serial and parallel schedules. The scheduled movement case checks the same poses as the direct ECS join. The static case repeatedly checks an unchanged revision. Two unrelated-work cases change velocity or create and retire an invisible entity before each sync. The sparse case moves one percent of the entities and synchronizes the graph. Timings exclude rendering, pathfinding, AI and I/O. The view workload checks a 1% visible region at 1,000, 10,000 and 100,000 instances. It reports the full scan, constructing the spatial index, and querying a prepared index separately. The movement case includes updating 1% of poses and querying the updated view. Include construction time on world replacement or when instance or global transform membership changes.

The fixed-step ground workload creates a grid of 1,000, 10,000 or 100,000
`Collider2D` bodies and one `Area2D` and `RayCast2D` per hundred bodies.
Each sensor initially detects one body. The sparse run moves one body per
sensor in and out of range. The benchmark checks both occupancy and ray
hits before and after the timed batches. `physics2d.static` measures reuse
with no changed spatial components. `physics2d.move_one_percent` includes
transform writes, propagation, retained-index updates and event generation.
These rows measure `GameApp::step` on the CPU without path planning, Rapier
body integration, rendering or window presentation. They cannot establish
a rendering frame rate.

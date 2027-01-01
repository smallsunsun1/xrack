# Cargo integration

Build a [Cargo game with Rust plugins and a Studio viewport](cargo-game.md).

[Back to the project README](../README.md)

## Choosing a setup

- For reusable Rust controls with typed `.xr` properties and signals, follow [Rust control packages](custom-items.md). [Draft](../examples/document-editor/README.md) consumes a separate control crate.
- For a browser canvas, follow the [WebAssembly example](../examples/web/README.md). It covers pure Rust views and ahead-of-time .xr compilation.
- Use [native Rust views](#write-a-native-view-entirely-in-rust) for a typed widget tree authored in Rust.
- For a declarative application, pair [the runtime and build helper](#use-xrack-in-a-cargo-project). Keep the helper, runtime, test crate and any explicit compiler override on the same release. The snippets below target the next release. Use the [source build](development.md#build-and-run) until the packages are available.
- Compile `.xr` files from their original paths so relative imports and assets resolve. Use the bundled [animation sequence](controls.md#animationsequence-and-springcurve) and [range gesture](models.md#rangegesturehandler) modules through their `xrack/ui/` imports.

## Write a native view entirely in Rust

For an independently drawn native control, try [Trace](../examples/rust-native/examples/trace.rs). It keeps its samples in Rust and reuses the plotted line when the tint changes. [Native control fields and painting](custom-items.md#private-rust-data-and-custom-drawing) cover the event and redraw rules.

The source checkout includes [Phase Lock](../examples/rust-native/src/lib.rs), a standalone game with a timing strip, a stack of pickable 3D plates and a restart button. Run it from the repository root.

```sh
bazel run //examples/rust-native:play
bazel test //examples/rust-native:native_test
```

For standalone Cargo development, use `cargo run --manifest-path examples/rust-native/Cargo.toml`. The [example manifest](../examples/rust-native/Cargo.toml) depends only on the local `xrack` crate at runtime. The application needs no `.xr` source, build script, compiler executable or interpreter. The library generates its typed widgets from the built-in item declarations at build time.

```rust
use xrack::ui::{app, Button, State, Window, px};

fn main() -> Result<(), String> {
    let count = State::new(0);
    app(move || {
        Window::new().width(px(260)).height(px(88)).child(
            Button::new().id("counter")
                .x(px(20)).y(px(20)).width(px(220)).height(px(48))
                .text(count.map(|n| format!("Count = {n}")))
                .on_clicked(count.action(|n| *n += 1))
        )
    }).run()
}
```

- Create state outside the view. Pass a state reference to a setter for a direct subscription or use `map` to compute a property. Keep the view free of side effects. Use `read` for non-cloneable worlds and `update` for changes. Finish a borrow before accessing the same state again.
- Compose typed widgets with `child` or `children`. Factor out functions returning a widget or `Element` for mixed children. Give movable siblings unique, stable `id` values. Unnamed siblings use their position as identity.
- Use `link_text(&query)`, `link_checked(&flag)` or `link_value(&volume)` for editable controls. A setter such as `text(&query)` reads the state without writing back. Assign changes from callbacks when the application owns the update policy.
- Pass a persistent `xrack::VecModel<String>` to `StandardListView::model` to render rows on demand. The runtime checks model order before committing a selection.
- Use `GameClock::new().running(true).steps_per_second(60).on_step(...)` for fixed steps. Its arguments are step seconds, elapsed seconds and tick number. Use `Camera2D` and `Area2D` for overlap events. The [tests](../examples/rust-native/tests/native.rs) cover input routing, collision transitions, clock lifetime and replaying the game.
- Compose a `SceneView3D` from `Node3D` and `Model3D`. Attach `GeometryHandle::for_scene_view(false)` with `observe` and query `scene_view().pick(point)` in local coordinates after layout. Use `App::with_scene_assets` for prepared meshes, environments and textures. Rust and the DSL share the same resource types and scene preparation.
- `App` implements `xrack::Component`. It works with the native host, `offscreen_view` and `xrack_testing::UiDriver`. A state change wakes the property or builder that read the value. Its nodes use the shared [update rules](architecture.md#update-plans-and-cache-ownership). Changing a rectangle's background can publish a new scene while retaining the layout. Component instances placed with `.view()` keep the update plans from their own backend. The generated setters describe intrinsic inputs. Specialized DSL behaviors such as declarative loaders, virtualized delegates and table editing still need separate adapter support. Imported `.xr` components do not automatically become Rust builders.

The [three-host regression](../tests/ui/hosts/behavior_test.rs) exercises the same changes in a Rust view and in the generated and interpreted versions of [two XR components](../tests/ui/hosts/behavior.xr). A two-way link writes before its change callback. Slider release reads the value again, so it observes an adjustment made by the callback. A click sampled before a control was replaced or its options changed can be rejected. Use `ComponentExt` to route typed actions to a concrete Rust component. A bare `dispatch` cannot supply typed callback arguments.

Use `link_styled_content` to edit a whole rich document. Formatting changes emit `styled-edited`. If the text also changes, `edited` follows. The calendar and time picker accept `link_date`, `link_display_month` and `link_time`. Wheel controls accept a string vector or a `VecModel<String>` with stable row identities.

### Bind a property

Choose the smallest part of the UI that depends on a value. For a single property, use the ordinary typed setter.

| Rust expression | What updates |
| --- | --- |
| `.text("Ready")` | The builder sets a constant. |
| `.text(&title)` | A `State<String>` or `Selection<String>` supplies text. XRack retains a handle. |
| `.text(count.map(i32::to_string))` | The property computes its next string on demand. |
| `.link_text(&title)` | The editor also writes user edits to the state. |
| `.text(title.get())` | The enclosing builder reads the current title and runs again on changes. |

If several inputs determine one property, combine them with `binding(move || ...)`. Only values read on the active branch trigger a refresh. Create the expression once and clone it when placing it in a reusable builder.

```rust
use xrack::ui::{app, binding, State, Text, Window};

let online = State::new(true);
let user = State::new(String::from("Alex"));
let status = binding(move || {
    if online.get() { format!("Hello, {}", user.get()) } else { "Offline".into() }
});
let window = app(move || Window::new().child(Text::new().text(status.clone())));
```

`map` borrows its input and returns an owned value. Use it with non-cloneable state too. A mapped expression can read other states. Keep it free of side effects. Assigning the same property again replaces its earlier binding, including any write-back. The initial focus handle is a mount setting and stays static. A helper wrapping a setter can take `impl IntoBinding<String>` to accept both constant and reactive text.

### Update a Rust subtree independently

Use `state.view(...)` when the value changes the child structure. A view can return `Element` for branches with different widget types. Use `xrack::ui::view(move || ...)` to read several sources or to isolate a generated component.

```rust
use xrack::ui::{app, Button, Element, State, Text, Window};

fn main() -> Result<(), String> {
    let expanded = State::new(false);
    let details = expanded.view(|open| -> Element {
        if *open {
            Text::new().text("Details").into()
        } else {
            Button::new().text("Collapsed").into()
        }
    });
    app(move || Window::new()
        .child(details.clone())
        .child(Button::new().y(xrack::ui::px(48)).text("Toggle")
            .on_clicked(expanded.action(|open| *open = !*open))))
        .run()
}
```

- A view adds no layout or accessibility node. The returned widget keeps its own `id`. Only dependencies read by the current branch are retained. Reading the same state in the parent subscribes the parent too.
- Create a view once and place a clone to reuse its result across parent changes. An inline `view(move || ...)` is also independent when only child state changes. When the parent supplies a new closure, XRack evaluates it again to pick up changed captures and event handlers.
- Give movable siblings stable, unique placement keys with `view(move || ...).key(row_id)`. Within the same mounted parent, the key preserves the subtree through a reorder. Unkeyed placements follow sibling positions. Removing a view drops its subscriptions, mounts and event routes.
- Use separate state handles or `State::select` to isolate updates within a shared value. A resize or an intrinsic size change can still invalidate parent layout.
- For an AOT widget, construct the component once and use `view(move || chart.view())`. The [flight dashboard](../examples/rust-widgets/src/lib.rs) places a reactive native sidebar and an AOT chart in two slots. The regular MLIR update plan remains in effect inside the chart.

### Subscribe to a field or a derived value

Keep related data in one `State<T>` when several fields change together. Create a `Selection<U>` once, then pass a reference to a setter or map the selected value. In this example, changing only the position does not invalidate the health label.

```rust
use xrack::ui::{app, px, Button, State, Text, Window};

struct Player {
    health: u32,
    position: i32,
}

fn main() -> Result<(), String> {
    let player = State::new(Player { health: 100, position: 0 });
    let health = player.select(|p| p.health);

    app(move || {
        Window::new()
            .child(Text::new().text(health.map(|hp| format!("HP {hp}"))))
            .child(Button::new().y(px(40)).text("Move")
                .on_clicked(player.action(|p| p.position += 1)))
            .child(Button::new().y(px(96)).text("Recover")
                .on_clicked(player.action(|p| p.health += 1)))
    }).run()
}
```

`State::get` and `State::read` subscribe to the entire value. `select` subscribes to the result of a pure function. It accepts a field, tuple or expression such as `player.select(|p| p.health > 0)`. Cloning a selection shares its computation. The selected value must implement `PartialEq`. Use `selection.read(|value| ...)` for non-cloneable results. `selection.get()` clones only the result. Write through the original state.

Each source write checks the live selections and recomputes those currently observed. Unchanged results do not wake subscribers. Combine related edits in one `State::update` to avoid intermediate notifications. Select small owned snapshots. Avoid expensive scans, side effects, reads from other states and handles that can change internally without a source update. If two fields have different owners or significantly different write rates, separate state handles can be cheaper.

[Phase Lock](../examples/rust-native/src/lib.rs) uses a single game state for the 3D world, score and cursor. The [flight dashboard](../examples/rust-widgets/src/lib.rs) refreshes the plot for each new sample and changes its action button only when the hull crosses zero.

### Use advanced controls from Rust

Use `xrack::ui` for native controls and `xrack::native` for [headless game logic](#reuse-game-and-graphics-logic-from-rust). Both are available directly from the `xrack` crate.

For composite controls, select the SDK components your application uses. Bazel and Cargo compile those declarations and their dependencies into a Rust module in the build output directory. Keep the selection in source control and leave the generated module in the build directory.

The [flight telemetry example](../examples/rust-widgets/src/lib.rs) builds a split layout, button and interactive chart entirely in Rust. The SDK generator reads the bundled control definitions and sends the selected components through the regular AOT compiler. Application code and the compiled binary need no XR sources. Generation requires a matching SDK at build time.

**Bazel** can select components by their public names. The generated library exposes the selected controls, their record types and enums. A single invocation shares type identities across all selected components.

```starlark
load("//bazel:xrack.bzl", "xr_widget_library")

xr_widget_library(
    name = "controls",
    widgets = ["AdaptiveListDetail", "GameHealth", "LineChart"],
)
```

Add `:controls` and `//crates/xrack:xrack` to the Rust application's dependencies. Run the full example with `bazel run //examples/rust-widgets:play`.

**Cargo** projects use `xrack` as a dependency and the matching `xrack-build` as a build dependency. The published build helper includes the host compiler by default. Select the SDK types in `build.rs`. The generated module is written to Cargo’s `OUT_DIR`.

```rust
fn main() -> std::io::Result<()> {
    xrack_build::widgets(&["AdaptiveListDetail", "GameHealth", "LineChart"])
}
```

Use `mod controls { xrack::include_widgets!(); }` at the crate root in Cargo applications. The widget API is the same for both builds.

```rust
use controls::GameHealth;

let mut health = GameHealth::builder()
    .spawn_health(80)
    .spawn_shield(15)
    .build();
assert_eq!(health.get_state().shield, 15);
health.invoke_advance(0.5);
```

- `Type::new()` constructs defaults. `Type::builder().field(value).build()` installs inputs before initializers run. Later `set_field` calls update a live instance. Output properties expose getters only.
- Use `field(&state)`, `field(state.map(...))` or `field(binding(move || ...))` for a reactive input. The setter follows the same rules as native Rust widgets. For writable non-list `in-out` properties, `link_field(&state)` also forwards writes to Rust. Use `bind_model_field` on a live component to share a mutable list model.
- Register callbacks or signals with `on_event` on the builder. For a live signal, keep the connection returned by `control.event().connect(...)`. Use `invoke_method` for public methods. Hyphens become underscores.
- Construct stateful controls outside the view closure. Cloning a generated component handle shares its state. Use a new instance for a second independent placement. Pass `&control` to `child`, or use `control.view().id("plot").x(px(20))` for placement. A generated window can be passed directly to `xrack::run`.
- Slot methods are generated from their declarations. For example, `panels.view().list(menu).detail(chart)` places native children inside `AdaptiveListDetail`. A component with `@children` accepts successive `.child(...)` calls. Parameterized repeated slots require a row delegate and are unsupported by this adapter.

To list the available SDK controls in a checkout, build `//crates/xrack-compiler:xrackc` and run `bazel-bin/crates/xrack-compiler/xrackc --emit widget-catalog crates/xrack/ui`.

For the [checkout Cargo example](../examples/rust-widgets/build.rs), run `XRACKC="$PWD/bazel-bin/crates/xrack-compiler/xrackc" cargo run --manifest-path examples/rust-widgets/Cargo.toml`. The checkout uses the local SDK. A custom SDK can set `XRACK_IMPORT_PATH` to the directory containing `xrack/ui`.

### Reuse game and graphics logic from Rust

The source checkout exports the same implementations used by the bundled XR components under `xrack::native`. Their records and enums live in `xrack::world`. This example schedules a typed command and advances one simulation step without a window, the XR compiler or the interpreter.

```rust
use xrack::native::game::{advance_schedule, schedule};
use xrack::world::{GameCommand, GameCommandValue, GameScheduleState};

let command = GameCommand {
    name: "select".into(),
    value: GameCommandValue::Index(3),
};
let queued = schedule(GameScheduleState::default(), 256, command.clone(), 1, 0);
assert!(queued.ok);
let step = advance_schedule(queued.state, 1);
assert_eq!(step.fired[0].command, command);
assert!(step.state.actions.is_empty());
```

Keep long-lived state in your game or a view's captured state. A command handler can enqueue the next action after installing `step.state`. The simulation delivers all actions due on this tick in ticket order.

| Module | Shared implementation |
| --- | --- |
| [game](../crates/xrack-runtime/src/native/game.rs) | Random streams, time limits, scheduled commands, health, inventory transactions and objectives |
| [replay](../crates/xrack-runtime/src/native/replay.rs) | Input runs, command playback, branches, command text and checkpoint fields |
| [audit](../crates/xrack-runtime/src/native/audit.rs) | Replay comparison, versioned archives and validation against `ArchiveLimits::STANDARD` |
| [archive](../crates/xrack-runtime/src/native/archive.rs) | Chunk and spawn saves with version and section checks |
| [racing](../crates/xrack-runtime/src/native/racing/mod.rs) | Race recordings, gate comparisons, exact finish poses, binary search and archive validation |
| [transition](../crates/xrack-runtime/src/native/transition.rs) | Phase changes and timing for scene and room switches |
| [history](../crates/xrack-runtime/src/native/history.rs) | Bounded undo and redo with a cursor that moves only after the host accepts the restore |
| [mesh](../crates/xrack-runtime/src/native/mesh/mod.rs) | Triangle adjacency, spatial indexing, obstacle masks, ground probes and weighted route planning |
| [navigation](../crates/xrack-runtime/src/native/navigation.rs) | Formation assignment, grid reservations, crowd separation and tile sweeps |
| [platform](../crates/xrack-runtime/src/native/platform.rs) | Candidate pairs, motion trial costs and paths for a platform character |
| [machine](../crates/xrack-runtime/src/native/machine.rs) | Hierarchical states, timers, transition selection and snapshot validation |
| [maze](../crates/xrack-runtime/src/native/maze.rs), [level](../crates/xrack-runtime/src/native/level.rs), [stage](../crates/xrack-runtime/src/native/stage/codec.rs) | Seeded generation, text formats, marker validation, door projection, portal queries and layer edits |
| [economy](../crates/xrack-runtime/src/native/economy.rs), [effects](../crates/xrack-runtime/src/native/effects.rs) | Loot, recipe batches, stat modifiers, timed stacks and ordered events |
| [policy](../crates/xrack-runtime/src/native/policy.rs) | Turns, selection, chunk streaming and cooperative movement checkpoints |
| [input](../crates/xrack-runtime/src/native/input.rs) | Gamepad bindings and input edges shared across devices |
| [animation](../crates/xrack-runtime/src/native/animation.rs), [skeleton](../crates/xrack-runtime/src/native/skeleton.rs) | Clip markers, blend weights, inverse bind transforms, track sampling, pose corrections and two-bone IK |
| [canvas](../crates/xrack-runtime/src/native/canvas.rs), [graphics](../crates/xrack-runtime/src/native/graphics.rs) | Per-context drawing state, path encoding, dirty regions, chart scales, projections and transform gizmos |

Keep one `NavigationMesh` per independent world. Bake when the topology changes and call `refresh_obstacles` for moving blockers. The mesh keeps its spatial index across queries. A successful rebake or a change to the blocked faces invalidates previously sampled ground locations.

```rust
use xrack::{Point3D, Vector3D, native::mesh::NavigationMesh};
use xrack::world::{MeshBake, NavigationPoint3D, NavigationTriangle3D};

let vertices = [(0., 0.), (2., 0.), (0., 2.)].map(|(x, z)| NavigationPoint3D {
    position: Point3D::new(x, 0., z),
});
let face = NavigationTriangle3D { a: 0, b: 1, c: 2, enabled: true };
let mut mesh = NavigationMesh::default();
assert!(mesh.bake(MeshBake::new(vertices.to_vec(), vec![face])).ok);
let start = mesh.ground_location(Point3D::new(0.25, 0., 0.25), 0.01);
assert!(mesh.allows_ground_step(&start, Vector3D::new(0.5, 0., 0.)));
```

For a skeleton, reuse the result of `skeleton::bind` while the bones and mask root are unchanged. Call `skeleton::sample` for each active track and pass the samples to `skeleton::solve`. The returned joints retain declaration order even when a child appears before its parent. For Canvas, keep one `canvas::CanvasStack` per drawing context. Saving captures the paint and clip state, leaving the current path and recorded drawing commands alone.

For a headless character simulation, create one configuration, borrow the map and carry the state forward. The platform planner uses this same motor for ordinary legs, lifts and portals.

```rust
use xrack::{Length, Point2D, TileCells};
use xrack::world::{MotorConfig, MotorInput, MotorState};

let config = MotorConfig { map_columns: 3, ..MotorConfig::standard() };
let cells = [0, 0, 0, 1, 1, 1];
let motor = config.motor(TileCells::Slice(&cells));
let start = MotorState::at(Point2D::new(Length(48.), Length(19.)));
let frame = motor.advance(start, MotorInput {
    seconds: 1.0 / 60.0, jump: true, ..Default::default()
});
assert!(frame.jumped);
assert!(frame.state.velocity.y.0 < 0.);
```

| Module | State and rules shared with XR |
| --- | --- |
| [character](../crates/xrack-runtime/src/native/character.rs), [portal](../crates/xrack-runtime/src/native/portal.rs) | Sweeps, platform carry and inherited velocity, ladder grips, jump buffering, lift and portal prediction |
| [blend](../crates/xrack-runtime/src/native/blend.rs) | Transition ordering, retained threshold tables, triangle sampling and validated replacement |
| [rooms](../crates/xrack-runtime/src/native/rooms.rs), [tactics](../crates/xrack-runtime/src/native/tactics.rs) | Detached room transitions, room archives, weighted turn plans and saved board validation |
| [particles](../crates/xrack-runtime/src/native/particles.rs), [motion](../crates/xrack-runtime/src/native/motion.rs) | Seeded emissions, expiry deltas, bounded steps and swept contact queries |
| [gameplay](../crates/xrack-runtime/src/native/gameplay.rs) | Ability checks, effect durations and capped stacking shared with the optional ECS adapters |

AOT calls registered `Native` functions with typed arguments. The generator derives conversion code for the record names used at each import site. The interpreter checks dynamic values against the same schema and calls the same Rust functions. Model inputs that require snapshots still copy their rows. Large tile maps passed as `IntRows` keep their model handle.

#### Headless planning and event delivery

The public types in `xrack::world` work with the following Rust modules. Each component instance owns its own solver, history or timer state. Create a separate instance for each independent simulation in Rust.

| Module | How to use it |
| --- | --- |
| [crowd](../crates/xrack-runtime/src/native/crowd.rs) | Call `CrowdSolver::plan` with a world-clearance predicate. Earlier actors reserve their chosen velocities first. |
| [behavior](../crates/xrack-runtime/src/native/behavior.rs) | Evaluate a nested `Behavior<A>` with `tick`. A flat XR definition uses the same short-circuit traversal and asks for one leaf at a time. |
| [circuit](../crates/xrack-runtime/src/native/circuit.rs) | Build the graph with `Circuit::build` and call `advance` with one input batch per tick. The result lists changed row indices and signals in dependency order. |
| [grid](../crates/xrack-runtime/src/native/grid/mod.rs) | Maintain exploration, project visible tile lighting with `light_rows` and validate footprints and protected routes with `BuildGrid`. |
| [contacts](../crates/xrack-runtime/src/native/contacts.rs) | Track stage visits, sensor dwell timers and peak impulses. Publish a batch before invoking application callbacks. |
| [clips](../crates/xrack-runtime/src/native/clips.rs) | Build a schedule after editing clips and sample it by time. The result identifies the current segment and local times for the crossfade. |

```rust
use xrack::native::circuit::Circuit;
use xrack::world::{CircuitNode, CircuitRule, CircuitSignal};

let Ok(mut circuit) = Circuit::build(vec![
    CircuitNode { id: "lamp".into(), rule: CircuitRule::Hold(2), inputs: vec!["switch".into()] },
    CircuitNode { id: "switch".into(), rule: CircuitRule::Input, inputs: vec![] },
]) else { return };
let inputs = [CircuitSignal { id: "switch".into(), active: true }];
circuit.advance(&inputs);
assert!(!circuit.active("lamp"));
circuit.advance(&inputs);
assert!(circuit.active("lamp"));
```

AOT code also calls [the typed world entry points](../crates/xrack-runtime/src/world/calls.rs) for spawn operations, body and sensor synchronization, world edits and queries. The same entry points guard handle validity and notification order for the interpreter. Save payload adapters use the validated field layout so an import alias preserves the archive format. Model snapshots and conversions to owned Rust lists can still copy rows.

For replay, own a `replay::GameReplay`, `replay::GameCommandReplay` or `audit::GameReplayAudit` per independent session. Send an operation with `apply` and read the returned status. Supply consistent rate, context and capacity fields on each request. Ordinary frame updates return only the current sample or batch. Request a snapshot when saving. An invalid load leaves the previous recording and cursor in place.

For plain Rust undo and redo, `xrack::native::history::History<T>` accepts the application's own snapshot type. A failed apply leaves the cursor unchanged. A new edit after undo removes the old redo branch.

```rust
use xrack::native::history::History;

let mut undo = History::default();
undo.begin(12, "Start");
assert!(undo.record(17, "Move", 64));
let mut position = 17;
assert!(undo.undo(|saved| {
    position = *saved;
    true
}));
assert_eq!(position, 12);
```

SDK widget selection uses public names. The codec and history names remain unchanged in `xrack_build::widgets` and `xr_widget_library`. For XR imports, select `GameWorldCodec` from `game_world.xr`, `GameSpawnSaveCodec` from `spawn_bodies.xr`, `ChunkWorldSaveCodec` from `chunk_stream.xr`, `RaceGhostArchiveCodec` from `race_ghost.xr`, and both history components from `checkpoints.xr`.

## Use XRack in a Cargo project

Cargo packages include the [offline MLIR render tables](../crates/xrack-renderer-wgpu/src/rdg/tables.rs). Frame submission, forward scheduling and supported built-in expressions use those tables without an LLVM dependency in the device runtime. Compile dynamic color effects into [effect packages](../mlir/docs/ImageGraph.md#offline-effect-packages) on the build host when fusion is required on a portable target.

These instructions use XRack `0.17.0`. The `xrack` crate provides components, models, desktop hosting, layout, rendering, and resources. `xrack-build` compiles `.xr` at Cargo build time.

Create an application using Rust 1.99.1 or later.

```sh
cargo new --bin --edition 2024 hello-xrack
cd hello-xrack
mkdir ui
```

Add these sections to `Cargo.toml`. `xrack` is the only runtime dependency the example needs.

```toml
[dependencies]
xrack = "=0.17.0"

[build-dependencies]
xrack-build = "=0.17.0"
```

Save the interface as `ui/app.xr`.

```xr
export component App inherits Window {
    title <- "Hello XRack";
    width <- 320px;
    height <- 160px;
    in-out property <int> count: 0;

    VerticalLayout {
        padding <- 16px;
        spacing <- 12px;
        Label { text <- "Count: " + root.count; }
        increment := Button {
            text <- "Add one";
            clicked() => { root.count += 1; }
        }
    }
}
```

Compile the entry file in `build.rs`. The entry can import other `.xr` files.

```rust
fn main() -> std::io::Result<()> {
    xrack_build::compile("ui/app.xr")
}
```

Include the generated component in `src/main.rs` and open the native window.

```rust
xrack::include_modules!();

fn main() -> Result<(), String> {
    xrack::run(App::new())
}
```

Run `cargo run`. Click **Add one** to update the text bound to `count`. Rerun Cargo after editing the `.xr` file to see the changes.

The published `xrack-build` asks Cargo for the `xrackc-bin-*` package matching the build host. Bazel builds the compiler archive. Cargo downloads and verifies it, and the build script unpacks the executable into `OUT_DIR`. The compiler emits Cargo file-change directives for the entry, imports, and embedded assets. When cross-compiling, the compiler still runs on the build host.

The [Cargo example](../examples/cargo-consumer) uses the same entry point. Framework contributors can point `XRACKC` at a custom compiler of the same version, or verify the default integration from the repository root using staged host packages.

```sh
CARGO_BAZEL_ISOLATED=false python3 tools/release/package_xrackc.py
python3 tools/release/test_cargo_consumer.py .tools/dist aarch64-apple-darwin
```

Replace the last argument with the host triple from `rustc -vV`. The script builds the example in a separate temporary directory.

<a name="在-cargo-项目中使用图表和-canvas"></a>

### Split large AOT outputs

Use `compile_group` in `build.rs` to select exported roots from one file. Each call produces a separate file under Cargo’s `OUT_DIR` and tracks imported sources and assets. Choose unique group names using ASCII letters, digits and underscores.

```rust
fn main() -> std::io::Result<()> {
    xrack_build::compile_group("ui/app.xr", "editor", &["Editor", "Toolbar"])?;
    xrack_build::compile_group("ui/app.xr", "reports", &["Reports"])
}
```

Include each file in its own module.

```rust
mod editor { xrack::include_modules!("editor"); }
mod reports { xrack::include_modules!("reports"); }
```

Keep components that exchange generated record types together. Selection includes dependencies, so two groups can each generate their own copy of a shared type. Groups always use AOT. Cargo may rerun the build script for both groups after a source edit. The compiler keeps an unchanged output’s modification time. Use separate crates for independent Rust compilation units. Bazel offers [xr_ui_groups](development.md#independent-aot-groups).

### Use charts and Canvas in a Cargo project

Versions of `xrack-build` that bundle standard modules install version-matched `.xr` modules alongside the host compiler. Add the imports at the top of the entry file and compile it with `xrack_build::compile("ui/app.xr")`.

```xr
import { ChartPoint, ChartSeries, LineChart } from "xrack/ui/charts.xr";
import { Canvas, Canvas2D } from "xrack/ui/canvas.xr";
import { Bars3D, Scatter3D, Surface3D } from "xrack/ui/charts3d.xr";
```

The compiler resolves relative imports inside those modules and tracks every source file. With Cargo's `live-reload` feature, the running component resolves standard modules through the same compiler. For AOT builds with an external `XRACKC`, a checkout of `xrack-build` also locates sibling `crates/xrack/ui` modules when neither the configured paths nor the compiler installation supplies them. For a registry build with a bare external compiler, point `XRACK_IMPORT_PATH` at the matching module root. [Editor setup and module lookup](editor.md) · [Charts and Canvas](controls.md#canvas-and-charts)

| Feature | Import path |
| --- | --- |
| 2D tile characters, sprite animation, and game particles | `xrack/ui/game2d.xr` |
| 3D third-person camera collision avoidance and waypoint navigation | `xrack/ui/game3d.xr` |
| Fixed-step input recording and replay | `xrack/ui/replay.xr` |
| Orthographic minimap | `xrack/ui/minimap3d.xr` |
| glTF animation | `xrack/ui/animation3d.xr` |
| 3D dragging and marquee selection | `xrack/ui/drag3d.xr` |
| 3D transform handles and history | `xrack/ui/transform_gizmo3d.xr` |
| 3D surface measurement | `xrack/ui/measure3d.xr` |
| PDF preview | `xrack/ui/pdf.xr` |

To customize a bundled control, copy the module and its relative imports from the matching `xrack` crate’s `ui/` directory into your project. Use project-relative paths for those copies. Run `cargo metadata --format-version 1` to find the crate's `manifest_path`.

### Preview PDFs in a Cargo project

A PDF host can use `xrack::pdf::PdfDocument` to parse a document and rasterize its pages, then pass the results to `PdfView`. [PDF preview](controls.md#pdf-preview)

### Load MLIR from Cargo

Enable the `interpreter` feature on `xrack` to load `.mlir` files generated with `xrackc --emit mlir` at runtime.

```toml
[dependencies]
xrack = { version = "<published-version>", features = ["interpreter"] }
```

```rust
use xrack::interpreter::load_mlir_file;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let program = load_mlir_file("counter.mlir")?;
    let ui = program.create("Counter")?;
    xrack::run(ui)?;
    Ok(())
}
```

Register `Fn` callbacks with `ui.on`. For a non-`pure` callback, use `ui.on_mut` to register an `FnMut` closure that modifies captured state.

Use `ui.get_snapshot("rows")` for a detached snapshot, like `get_rows()` in generated Rust. Use `record_model` or `string_model` to work with the shared model when updating rows in place or preserving row identities.

The published packages select Bazel-built MLIR static libraries for the target platform. Building an app requires Rust and the platform's ordinary linking tools. Resolve resource paths relative to the `.mlir` file. Verify release artifacts with `python3 tools/release/test_cargo_consumer.py .tools/dist <host-triple> --interpreter`.

### Play local video and HLS

With XRack's `media` feature enabled, `xrack::run` and `xrack::run_desktop` register the `MediaPlayer` and `SoundEffect` backend. You can also enable `interpreter`. Cargo selects a target-specific `xrack-media-bin-*` package containing the media libraries built by Bazel. The application build requires neither a system FFmpeg installation nor Bazel.

```toml
[dependencies]
xrack = { version = "=0.17.0", features = ["media"] }
```

The media libraries are shipped with the app executable. Supported targets are macOS arm64, Linux GNU arm64 and x64, and Windows MSVC arm64 and x64. Custom hosts register the backend by calling `xrack::install_media()`. To use a different media library, point `XRACK_MEDIA_LIBRARY` at the absolute path to a compatible library. Release assets include the corresponding FFmpeg source and build configuration. [MediaPlayer usage](controls.md#mediaplayer)

Use `MediaPlayer { source: "https://example.org/live.m3u8"; autoplay: true; }` to play an HLS stream. Run `python3 tools/release/test_cargo_consumer.py <host-triple> --media --published` to test an external Cargo project against crates.io. The test serves a local stream using small HLS segments from this repository.

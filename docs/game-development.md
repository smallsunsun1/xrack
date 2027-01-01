# Game development in XRack

Play [Emberwatch](../examples/emberwatch/README.md) for a standalone third-person adventure. It includes a desktop launcher, Chrome WebGPU host, mobile export scenario and a command replay test.

[Build a reusable wave and test it in an installed game](game-kits.md) covers bounded spawning, shared XRack functions, typed item definitions and release checks.

See the [scene authoring panel](../examples/game-editor/README.md) and [world content, GPU passes and production limits](engine-production.md) for the native large-world workflow.

Choose the smallest working game for the behavior you want to build.

| Development task | Runnable starting point | API or workflow |
| --- | --- | --- |
| Build a side-scrolling action game for desktop and WebGPU | [Tidelight](../examples/tidelight/README.md) | [Rig controllers, layered materials, water and particle events](game-art-effects.md) |
| Build an independent Cargo game with Rust plugins | [Orbit](../templates/cargo-game/lib.rs.in) | [Studio, scene editing, resource keys and packaging](cargo-game.md) |
| Ship a project-owned HUD with local players and saved progress | [Field kit](../templates/field-kit/README.md) | [Game sessions](game-sessions.md), scene travel, inventory, input profiles, script traces and native player kits |
| Build movement and interactions in Studio | [Automatic gate](../examples/game-editor/samples/gate.xr), [jumping](../examples/game-editor/samples/character.xr), [side view](../examples/game-editor/samples/platform.xr) | [Choose a controller](#choose-a-controller), [detect contact](#collisions-and-sensors), [time a hit](#frame-timing-and-markers) |
| Animate a layered sprite in a destructible hex map | [Breakwater](game-art-effects.md) | Rigged accessories, pointer navigation, live light, debris, event-driven effects and an installable release |
| Make a lit 2D platformer | [Lantern Relay](#lantern-relay) | Contact markers, two-track skeletal animation, tile shadows, particle curves and gamepad-style touch controls |
| Build a new grid game with 2D and 3D views | [Switchyard](../templates/switchyard/README.md) | [VS Code project creation](editor.md#start-a-2d3d-game-project), stage grid, markers, checkpoints |
| Author tile levels and program puzzle logic | [Marker Workshop](../examples/beacon-relay/marker-workshop.xr) | [Stage editing](editor.md), `.xrstage`, Tiled stage import, live preview |
| Build a Rust game without an application DSL | [Phase Lock](../examples/rust-native/src/lib.rs) | [Native Rust views](cargo.md), state selections, timing and picking |
| Run a world with independent entities | [Ironwood](../examples/ironwood/README.md) | [ECS](ecs.md), continuous movement, map authoring, fixed ticks, AI and replay |
| Validate the player outside a window | [Ironwood simulation](../examples/ironwood/headless.rs) | Headless tests, map validation, command recordings, deterministic seeds |

For large authored worlds, see [streaming and simulation](open-world.md) for stable object keys, rate limits, checkpoint recovery, peer projections and the headless workload.

## Surface study

Run `bazel run -c opt //examples/puzzle3d:play_material_layers`. The left
sphere is the base material. The right sphere adds film interference,
fiber sheen, anisotropic reflections and clearcoat. **Sweep light**
moves the key light. **Fine mesh** switches both spheres between coarse
and detailed geometry so you can distinguish silhouette changes from
changes in shading. **Reset** keeps the current rendering path.

Launch with `XRACK_RT_MODE=path` and `XRACK_RAY_TRACING=auto` to start
the study in [path tracing mode](ray-tracing.md). **Ray tracing**
toggles the viewport request. Check `XRACK_RT_STATS=1` to confirm the
active backend. The small comparison view uses the engine filter.
When idle, it requests up to 64 path frames for a cleaner still image.
Ray Reconstruction needs an eligible full-size viewport and the optional
[NGX bundle](../crates/xrack-renderer-wgpu/native/ngx/README.md).

For a moving source, run
`bazel run //examples/puzzle3d:play_particle_trails -- --birth-track --distance`.
Toggle **By distance** to compare regular spacing with timed births on a
variable-speed path. Switch on **Carry 50%** to add the nozzle velocity.
Both this player and
`//examples/puzzle3d:play_animation_cues` use external art. Install
each executable with its adjacent `.xrassets` inventory and the named
`.xra` files under `content/`. Run the installed player with
`--verify-assets` before launching a copied build.

### Align a clip to a docking pad

Run `bazel run //examples/puzzle3d:play_animation_cues -- --dock`.
Select **End pose** and toggle **Motion warp**. The imported Slide clip
travels two scene units. Its unmodified end misses either pad by 3.51
units. **Switch pad** chooses a mirrored target and heading at the same
clip time. The dotted path and the two jets sample the same route.
**Exhaust** turns off both particle emitters and the engine light.

[`MotionDock`](../examples/puzzle3d/animation_cues.xr) computes its
transform from the start of the clip on every seek. Only the target or
the warp setting changes the 17 emission keys. This keeps old particles
on the flight path when the shuttle turns. Each nozzle has a local
offset that rotates with the pose at birth. The demo uses a raster
viewport with multisampling and dynamic lights.

## One native player for the rendering samples

Build `//examples/render-lab:xrack_render_lab` to share the renderer and
window host across five samples. The standalone example targets remain
available. Select the scene before initializing graphics.

```sh
bazel run -c opt //examples/render-lab:xrack_render_lab -- relay
bazel run -c opt //examples/render-lab:xrack_render_lab -- watch
bazel run -c opt //examples/render-lab:xrack_render_lab -- dock
bazel run -c opt //examples/render-lab:xrack_render_lab -- trails
bazel run -c opt //examples/render-lab:xrack_render_lab -- surface
bazel run -c opt //examples/render-lab:xrack_render_lab -- cues
```

For a portable install, copy the executable and `xrack_render_lab.xrassets`
from `examples/render-lab` under `bazel-bin`. Put the three listed packs in
`content/` beside the executable. They come from `examples/beacon-relay`
and `examples/puzzle3d` in the same output tree. Use `--verify-assets` to
check the whole installation without starting a window. Each normal launch
opens only the index needed by its selected component. The surface study
uses procedural geometry. `relay` and `watch` start in moonlight and accept
`--local-mask` for comparison.

## Lantern Relay

Run `bazel run //examples/beacon-relay:play_lantern_relay`. Move with A and D
or the left and right arrows. Press W, Up or Space to jump. Press again for
one mid-air jump. Collect all three lights and land at the green hatch.
R restarts the round. The pads also accept touch. Toggle **Materials**
to compare the same scene with and without the normal and ORM maps.
Press N or tap **Moonlight** for cool directional light, soft beam
shadows, a distance-sampled spark trail and landing transitions. This
switch leaves the collision controller, collectibles and route unchanged.

Add `-- --demo --moonlight` to the Bazel run command for a five-second
automatic run. The player goes through the same collision solver, prints
the outcome and closes the window. The default beam traces a shared
grid. Use `--local-mask` for the moving canvas version. Set
`XRACK_FRAME_PROFILE_DIR` to an absolute directory before launching
to capture native frame timings.

The player fits its 960 × 576 playfield into the available window using
[GameViewport2D](../crates/xrack/ui/game_viewport2d.xr). The collision grid
and light coordinates stay fixed across resizes. For 1080p and 4K offscreen
measurements see the [Lantern Relay benchmark](../benchmarks/README.md).

1. [The player](../examples/beacon-relay/lantern-relay.xr) uses a 60 Hz
   `GameClock` and `TileCharacter2D`. Tap counts carry quick presses across
   tick boundaries. The collision map doubles as the shadow geometry.
2. [The rig](../examples/beacon-relay/lamplighter.xr) maps walk markers
   to run markers, cross-fades the pose and raises one arm in flight.
   A joint attachment supplies the lamp position.
3. [The hall](../examples/beacon-relay/lantern-room.xr) draws paint,
   normal and ORM textures from the same occupied cells. A visibility mask
   affects just the beam. Emissive details remain lit behind the walls.
4. A seeded burst plays the [four-cell spark strip](../examples/beacon-relay/lantern-spark.svg)
   when the player collects each light. `external_assets = True` keeps both
   SVG files in the external pack. Keep the player, its `.xrassets` manifest
   and the matching `content` directory together when copying the game.
   Run the player with `--verify-assets` to check the pack without a window.

With a GPU, run `bazel test //examples/beacon-relay:lantern_relay_test`.
The test sends keyboard and touch input, then checks a full jump route
against the interpreter. Captured frames cover the material switch, jumps,
each pickup, the exit and reset.

## Game and editor packages

Use [xrack-game](../crates/xrack-game/src/lib.rs) for native modules,
systems and scene data. [xrack-game-editor](../crates/xrack-game-editor/README.md)
hosts authored simulations, the remote protocol and the optional desktop
authoring interface. The [hybrid project](../examples/game-editor/README.md#mixing-native-systems-scripts-and-studio)
demonstrates how to keep local overrides across native code changes,
link an XRack script and build a consistent snapshot.

### Run an authored scene without Studio

Use [SceneWorld](../crates/xrack-game/src/play/bootstrap.rs) for scene components, physics, commands and fixed-step simulation. It is available in `xrack-game` without the `studio` feature. The smaller [Game](../crates/xrack-game/src/modules.rs) API remains available for hosts choosing their own ECS systems and palette.

```rust
use xrack_game::{GameSession, GameplayCommand, map::WorldMap, play};

fn simulate() -> Result<(), Box<dyn std::error::Error>> {
    let modules = play::modules()?;
    let mut map = WorldMap::new([36, 24], [100, 100])?;
    let actor = map.place("spawn", [500, 500])?;
    let mut game = play::SceneWorld::start(&map, &modules)?;
    game.issue(&GameplayCommand::Move { actor, point: [0.0, 0.0] })?;
    game.drive_to(25, 25)?;

    let save = game.checkpoint(&map, &modules)?;
    let mut resumed = play::SceneWorld::restore(&map, &save, &modules)?;
    assert_eq!(resumed.clock().tick, 25);
    resumed.step_checked()?;
    Ok(())
}
```

`SceneWorld::record_actions("arena", ReplayMode::Gameplay)` begins a trial at tick zero. The world applies and records accepted `issue` calls. Use `finish_recording()` for the tape and `replay_actions("arena", tape)` on a fresh world. A replay pauses at its last tick or on a difference. `branch_recording()` keeps the completed prefix. A local input actor with at least one named action is required.

Use `GameplayCommand::SpawnTree { owner, at }` to queue a hierarchy at map coordinates. The owner needs a `TreeSpawner` with an authored prototype. Use `GameplayCommand::RecycleTree { owner, root }` to retire a specific instance or pass `None` for the oldest. Both commands commit in placement order after simulation and actor events. Checkpoints retain uncommitted orders and any pending ready events. Script requests use the same spawner and run again during playback.

The [game core](../crates/xrack-game/src/play/mod.rs) owns component declarations, admission and retirement, movement, commands, simulation events and replay validation. [Studio's host](../crates/xrack-game-editor/src/play/bootstrap.rs) extends the schema with script and asset-editing records. It supplies the actor VM, debugger, project campaign and presentation adapters. Use that host to execute a scene containing XRack actor sources. A bare world has no script loader or project shop. Restoring a checkpoint pauses it. Call `set_paused(false)` to resume automatic stepping.

A new rule belongs in the core if a native game, installed player and Studio should agree on its outcome. Keep file dialogs, undo history, device input mapping, binding a VM and displaying a breakpoint in the host. Both consume the same [tick pipeline](../crates/xrack-game/src/play/tick.rs). The [cross-host test](../crates/xrack-game-editor/src/play/trial_tests.rs) swaps checkpoints during combat and compares the state at each step.

```sh
CARGO_TARGET_DIR=.tools/cargo-build cargo test --no-default-features -p xrack-game --lib play::tests
bazel test --config=fast-ui //crates/xrack-game:game_test //crates/xrack-game-editor:editor_test //examples/game-editor:watchtower_test
```

### Run independent game worlds

Use [WorldSet](../crates/xrack-game/src/worlds/mod.rs) to run multiple instances of a level on one owner thread. Every instance has its own ECS world, schedule, systems, event readers, AI state, clock and physics host. Only share assets and application resources explicitly. A [PhysicsSpace](../examples/game-editor/README.md#independent-physics-spaces) isolates solvers within a single game world. A TimeDomain changes the clock of a branch in that world.

Run the [two-arena example](../examples/game-editor/independent_worlds.rs) from the repository root.

```sh
bazel run //examples/game-editor:independent_worlds
```

The demo loads the same arena twice. A runs at 150%. B starts with automatic decisions disabled and pauses for one frame. The sender for B queues a ping during pause. A then hibernates and releases its runtime while B resumes. Watch the tick, update and message counters. A's original sender closes permanently.

```rust
use xrack_game::{WorldSet, map::WorldMap, play};

fn run(map: &WorldMap) -> Result<(), Box<dyn std::error::Error>> {
    let modules = play::modules()?;
    let mut worlds = WorldSet::new();
    let a = worlds.mount(play::SceneWorld::start(map, &modules)?)?;
    let b = worlds.mount(play::SceneWorld::start(map, &modules)?)?;
    worlds.set_rate(a, 150)?;
    worlds.set_ai_enabled(b, false)?;
    worlds.pause(b, true)?;

    for (id, report) in worlds.advance(play::STEP) {
        if let Some(error) = report.error {
            eprintln!("World {id:?} paused after {error}");
        }
    }
    let saved = worlds.hibernate(a, |scene| scene.checkpoint(map, &modules))?;
    let resumed = worlds.wake(&saved, |save| {
        play::SceneWorld::restore(map, save, &modules)
    })?;
    assert_ne!(a, resumed);
    worlds.unload(b)?;
    worlds.unload(resumed)?;
    Ok(())
}
```

**Scheduling.** A set holds a single session type. Choose `GameApp` for custom schedules, `RunningGame` for a prepared game, `SceneWorld` for authored scenes, `GameRuntime` for native extraction, or the editor's `play::Session` for scripted worlds. Each session follows its normal fixed-step path, including internal ECS parallelism. The default `advance` runs whole worlds in mount order. Use `advance_parallel` for independent simulations with shared worker limits. Each consumes its own elapsed time at 1–400%, with an independent fractional remainder and catch-up limit. Explicit `step(id)` advances a paused world once. Waiting during pause does not build a backlog.

**Failure and recovery.** A `GameSession` exposes its `simulation_state()` to the caller. The recovery path depends on when the failure happened.

- A rejected preflight for the first step of a frame leaves the previous clock and fractional time intact. A `WorldSet` pauses the affected world before draining its mailbox. Correct the invalid configuration, resume that world and retry the same elapsed time. Queued inputs stay in order.
- An error after mutation begins sets `SimulationState::Failed` and restores the last committed time on both the app and the ECS clock. Systems may already have written components or called a host. Inspect those partial writes for diagnosis. The world rejects further steps, snapshots, hibernation and input. Studio also blocks edits and logic reload on the failed instance. Use Restart to create a fresh instance from the draft or restore a committed checkpoint, then apply the corrected script. Other worlds continue normally.
- `GameError::Presentation` reports a failure after the simulation advanced. For example, a new mesh may exceed the graphics budget. The world keeps its committed tick and the renderer retains the last valid projection on extraction failure. A `WorldSet` reports the completed step and pauses that world. After correcting the budget or asset binding, a standalone `GameRuntime` can retry extraction with `advance(Duration::ZERO)` without consuming another input or repeating an actor event.

The [failure tests](../crates/xrack-game/src/worlds/failure_tests.rs) exercise a rejected batch, admission and physics errors, a failed network stream and independent progress of a sibling world. Run them with `bazel test //crates/xrack-game:game_test --test_arg=worlds::failure_tests`. The [mutation checks](../tools/ci/README.md#check-that-the-tests-detect-a-regression) also verify that the tests catch a stale ECS clock, an exposed snapshot and premature mailbox delivery.

**AI.** `set_ai_enabled` controls autonomous Brain choices and target acquisition in one world. Pending casts and player orders continue. For custom decision systems, use `xrack_game::worlds::ai_enabled(world)`. Identical actor IDs, factions, groups and Blackboard data in another mount have no effect on target selection.

**Messages.** Obtain a cloneable sender with `worlds.sender(id)?`. Send typed events with `send(event)`. They appear in `world.current_events::<T>()` after event rotation and before the next Input stage. Use `command(GameplayCommand::Notify { ... })` to reach scripted groups in a SceneWorld or Studio session. Gameplay commands are validated on the owning thread. Inspect `report.rejected` for invalid senders or actions. Payloads and group names never broadcast across worlds. To forward a message, explicitly pass the destination's sender to the source. An advance snapshots all due inboxes before any world runs, so forwarded work waits for the next host advance. Paused worlds retain their queues. Each inbox defaults to 256 messages and returns `PostError::Full` at capacity.

**Lifetime.** Keep the mount's `token(id)` in background tasks and attach subscription guards or resource leases with `retain(id, guard)`. On tick failure after mutation, unload, replacement or hibernation, old tokens expire, pending external work is discarded and late sends return `PostError::Closed`. A failed replacement preparation leaves the old world running. A successful replacement starts a new identity with fresh scheduling settings. Use `hibernate` and `wake` to preserve the clock, rate, pause and AI settings with a host-defined snapshot. Only committed state enters the snapshot. Restore the matching fixed step and tick, then reacquire senders, subscriptions and scene handles. See the [scripted-world tests](../examples/game-editor/gameplay_test/groups.rs).

### Parallel worlds and GPU viewports

Run the [four-world monitor](../examples/game-editor/world_views.rs) to animate four independent particle fields in the same window. Each panel has a separate clock, a pause button, a live instance count in the header total, and a GPU reservation readout.

```sh
bazel run //examples/game-editor:world_views -- --actors 10000 --workers 4
bazel run //examples/game-editor:world_views -- --benchmark --actors 10000 --workers 4 --frames 120 --snapshot "$PWD/worlds.png" --csv "$PWD/worlds.csv"
bazel test //examples/game-editor:world_views_test
```

**Simulation.** Supply a shared `xrack_ecs::ComputeBudget` to [WorldSet::advance_parallel](../crates/xrack-game/src/worlds/parallel.rs). It counts the calling thread. A single participant, one due world, or a platform without the worker pool uses serial execution. Input, PreUpdate, Update and the ECS Physics stage run on borrowed world data. After all workers join, the host advances each physics solver in mount order. PostUpdate and Extract run as another batch. Script callbacks, renderer handles and device work stay on the owner thread. World messages still enter only at a host boundary. Avoid communicating through global mutable data in systems. Each world can run several fixed steps, with a barrier between successive steps.

**Rendering.** Create one [WorldViews](../crates/xrack/src/engine/views.rs) per display group. Attach one `RenderWorld` to each world and give the corresponding `SceneView3D` a unique element ID. Give each GPU batch a unique extension name. A budget is expressed in bytes. The atlas limit is included in the GPU limit. Scene reservations use the maximum batch capacity. Shared scratch memory, temporary render targets, driver overhead and per-frame texture upload limits remain device-wide. The combined allowance does not raise the renderer's device limit.

```rust
use xrack::engine::{SceneBudget, WorldViews};
use xrack::ecs::ComputeBudget;
use std::num::NonZeroUsize;

let cpu = ComputeBudget::new(NonZeroUsize::new(4).unwrap_or(NonZeroUsize::MIN));
let mut views = WorldViews::new(128 << 20);
views.set_workers(Some(cpu.clone()));
views.attach(&mut worlds, left, "left", left_renderer,
    SceneBudget { gpu_bytes: 48 << 20, atlas_bytes: 8 << 20 })?;
views.attach(&mut worlds, right, "right", right_renderer,
    SceneBudget { gpu_bytes: 80 << 20, atlas_bytes: 16 << 20 })?;
let simulation = worlds.advance_parallel(elapsed, &cpu);
let (image, reports) = views.frame(&worlds, renderer, &ui, |r, scene| {
    r.snapshot(scene, 1440, 920, 1., &Default::default())
})?;
```

For custom submissions, `frame` binds each projection to a copy of the authored UI and calls the submitter once. For a normal game window, call `update` and bind `extensions(id)` to each view's string list. Refresh that list when shard membership changes. The [example layout](../examples/game-editor/world_views.xr) uses fixed populations and updates each view's revision from its simulation tick. The host that submits a custom frame owns its presentation receipts.

Check each report independently. Rejected growth keeps the prior published rows, while other views can advance. Increase the quota with `set_budget` or reduce the population and try again. Unloading or replacing the world invalidates its view and releases its logical allowance. The renderer may retain shared allocations.

**Benchmark interpretation.** The monitor warms up for 12 pairs, alternates execution order and compares complete RGBA images. The CSV separates fixed-step simulation, instance projection and the remaining offscreen render including synchronization and CPU readback. The total excludes image comparison and PNG encoding. Use native presentation telemetry to measure actual display cadence.

### Share one presentation between two clocks

A fixed-step callback can call `xrack_runtime::coalesce_frame_presentation()` when it has published a pose and the following FrameAnimation only samples that model. See [Ironwood](../examples/ironwood/lib.rs) and [timer delivery](../crates/xrack-runtime/src/host/timer.rs). Both callbacks still execute in order. The native host, preview and test driver can prepare the scene once after the pair.

Only opt in for two permanently mounted frame registrations. The call affects the final fixed step in the current batch. A hidden animation, a third registration, a different delivery order, a pending focus or scroll request, or a swipe event preserves the normal barrier. The second timer checks its current configuration before invoking the handler. Keep the normal refresh when a callback needs intermediate layout, hit testing or a new component tree.

### Resident instance motion

```sh
bazel run //examples/game-editor:world_views -- --resident --actors 10000
bazel run //examples/game-editor:world_views -- --resident --benchmark --actors 10000 --frames 120 --csv "$PWD/resident.csv"
```

Use [GpuWorld::with_resident_motion](../crates/xrack-renderer-wgpu/src/scene3d/world/motion.rs) on a new non-voxelized batch. Supply one track for each slot, in storage order. Each track contains two optional translation waves. Set unused coefficients to zero. A wave adds `sine * sin(phase + seconds * speed) + cosine * cos(phase + seconds * speed)` to the rest pose. Phases are in radians. The shader runs before visibility classification. Pausing, seeking and changing the time scale use the same absolute clock as the other render passes.

The GPU keeps the rest poses and motion parameters resident. A slot adds 64 bytes of track storage and 80 bytes for the second actor buffer. Both are charged against its scene budget. Sparse CPU edits update rest poses. A reused slot keeps its track. Keep identity-sensitive physics, hit testing, multiplayer state and replay on the authoritative CPU simulation. These decorative offsets do not update ECS transforms or CPU spatial indices.

With `--resident --benchmark`, both paths use the parallel CPU scheduler. The reference also updates every particle transform on the CPU. The GPU path only changes the clock after setup. Compare the four rendered regions, excluding the different reservation labels. Check that motion dispatches occurred and that warm actor uploads stayed at zero. The example tolerates at most 0.1% differing viewport pixels per pair because CPU and GPU trigonometry round differently. The default serial/parallel test still requires identical full frames.

### Keyframed GPU roots

[`GpuWorld::with_root_segments`](../crates/xrack-renderer-wgpu/src/scene3d/world/motion.rs)
is the fixed-step counterpart of the wave API. Install one segment per allocated
slot on a fresh, non-voxelized batch. Each segment holds two world-space offsets
relative to the submitted rest position, two absolute XYZW rotations and the
interval in seconds. Offsets interpolate linearly. Rotations use normalized
linear interpolation with quaternion sign correction. Outside the interval the
nearest endpoint is held.

```rust
use xrack::renderer::gpu_world::{GpuWorld, RootSegment};

fn prepare(world: GpuWorld) -> Result<GpuWorld, String> {
    let tracks = vec![RootSegment::default(); world.capacity() as usize];
    world.with_root_segments(tracks)
}

fn advance(world: &GpuWorld) -> Result<(), String> {
    let step = RootSegment {
        offsets: [[0., 0., 0.], [1., 0., 0.]],
        seconds: [1., 1.05],
        ..Default::default()
    };
    world.update_root_segments(&[(0, step)])?;
    world.set_time(1.025)
}
```

Submit rest actors after `prepare`. Publish sorted, unique slot edits at the
simulation boundary. A bad index, nonfinite value, invalid rotation or
non-increasing interval rejects the whole edit. A slot keeps its track after
reuse. Replace it on spawn. A time-only frame resamples the resident buffers
without resending the actor array. One edited track costs 64 bytes. Camera
classification, GPU picking and native shadow selection consume the sampled
transforms. Only the original simulation owns collision and gameplay state.

Native shadows maintain a mask and a conservative envelope per 64 physical
actors. A sparse edit repairs the touched leaves, then reduces their bounds
with the other cached leaves. A membership change can replace the candidate
index buffer. The light pass still considers camera-invisible casters. Check
`caster_rows_scanned`, `caster_list_uploads`, `motion_bytes` and
`actor_bytes` separately. For streamed geometry, the asset workers check
and pack vertex pages before the renderer spends its upload allowance.
A refinement remains unavailable until all its data is queued.

### Bounded simulation ownership

On native hosts, [`SimulationThread`](../crates/xrack-game/src/simulation.rs)
constructs its world on a dedicated worker. Submit one command batch per
fixed step with `try_step`. The outstanding limit includes unread snapshots.
On `SubmitError::Full(input)`, keep that input and retry it after receiving a
snapshot. Use `poll` in a window and retain the last complete snapshot on
`Ok(None)`. The blocking `receive` path is intended for deterministic tests.
`finish` joins the worker and leaves all accepted snapshots available.
Step closures should finish without waiting for the UI thread, including
during shutdown.

For [`SceneRows`](../crates/xrack-game/src/presentation.rs), save `order()`
after publishing membership. Use `update_slots` for sparse samples from
that snapshot. A new order invalidates the token, even after a reorder and
undo. The projection checks the token and all indices before calling the
sampler. Keep the full-key `update_changed` path for callers without a token.

### Sample fixed-step translations on an instance stream

A native host that already owns two simulation snapshots can call
[`SceneRows::set_translation_sample`](../crates/xrack-game/src/presentation.rs)
after `update` or `update_changed` and before the next scene evaluation.
Pass one pair of XYZ translations per model row in current row order. Share
the endpoint array between display samples of the same fixed step. Use
`None` to clear the hint. A different row count, model revision or invalid
fraction prevents reuse. Keep authoritative row values up to date for input,
layout, replay, the interpreter and backends without storage buffers.

```rust
let sample = xrack_runtime::TranslationSample {
    endpoints: endpoints.clone(), // Arc<[[[f64; 3]; 2]]>
    fraction: alpha,              // 0.0 through 1.0
};
projection.set_translation_sample(Some(sample));
```

The renderer accepts translations whose shader arithmetic can reproduce
the current CPU words with and without fused multiply-add. Other edits
travel as literal data. A position lookup is only a compression hint. The renderer retains the slot mapping for the current immutable endpoints and checks each reconstructed word even when slots move. It
never defines identity or handles selection. Changes to the mesh, yaw,
animation palette or a transformed attachment still use their normal paths.
The first eligible repeat supplies the motion segment for a view. A stream
without a compatible previous buffer uses ordinary instance upload.

The instance renderer keeps the root buffer, sparse edit buffer and bind
group across samples and fixed steps. It uploads the changed span of the
next root table. A pure, exactly reproducible translation can use a 16-byte
phase packet. A mixed pose can also carry axis exclusions and masked rows
of literal values. Ordered buffer copies keep queued frames independent.
CPU scene preparation and validation still run for these models.

In [Ironwood](../examples/ironwood/README.md#interactive-simulation-and-replay),
check `frame_bench` stderr for `keyframe_bytes` and `packet_bytes` (uploads),
`phase_only` (dispatches with just the phase header), `binding_reuses` and
`motion_allocations` (root and packet buffers). Counts include warm-up.
A binding reuse can still upload data. The typed native host supplies the
translation hint. The live interpreter keeps ordinary value snapshots.

### Retained character poses and GPU skeletal animation

Mounted 3D views retain exact rig-local samples by asset identity, clip,
sample time, instance range and attachment requirements. Characters with
the same sampled phase share mesh placements, joint bounds and skin poses.
The viewport keeps the previous traversal and a bounded history for active
rigs (up to 2,048 older samples and 8,192 placements). Actor transforms,
tints, visibility, source rows and picking remain per instance. A replacement
asset has a different identity. A removed rig loses its viewport history.
Layered motion, blends and overrides that need individual evaluation keep
the regular sampling path.

For eligible live shaded crowds, a compute pass multiplies joint world
transforms by the skeleton's inverse bind matrices. The pass writes directly
into stable draw slots used by color and shadow passes. It also caches
completed palettes on the device. Storage for 2,048 pages of 128 joints
uses 12 MiB plus the input, rig and draw buffers. It is allocated on demand.
The batch accepts up to 128 distinct poses and 32 rigs. Smaller groups,
unsupported devices, morph combinations and overflow use CPU palettes.
The vertex shader performs skinning in either case. CPU clip sampling,
animated bounds, picking and the reference palette for a cache miss remain
available. The renderer invalidates pending GPU state on discarded encoders.

See [Ironwood's comparison commands](../examples/ironwood/README.md#skeletal-animation-and-retained-character-poses)
for the two execution hosts and upload counters.

### Game window submission

On macOS with Metal, a double-buffered, uncapped game with `prepare_ahead`
enabled can hand immutable painter packets to the window worker. The UI
thread runs the next callbacks while the worker encodes and submits. The
game gate owns the submission ticket through completion and consumes a
prepared sample once, even after several wakeups. Scene traversal, input and
mutable UI state remain on the UI thread. Single-buffer, late-input and
rate-limited windows retain their original scheduling policy.

Compare a native trace with `XRACK_RENDER_THREAD=0` to isolate handoff.
Use the pipeline CSV to check `overlap_us` and the Metal presentation stream
to measure actual frame intervals. A lower UI recording time can reflect
work moving to the worker. The [Ironwood example](../examples/ironwood/README.md#retained-hud-and-local-visibility-updates)
also exposes command and transfer counters.

### Parallel work inside a single world

```sh
bazel run //examples/game-editor:world_systems
```

The [benchmark](../examples/game-editor/world_systems.rs) alternates one and four participants on the same workload. It measures forced target acquisition, an ordinary retained-target tick, and a formation order. It compares target choices, vitals and routes outside the timed interval. The acquisition burst is deliberately more expensive than a steady encounter.

The [perception pass](../crates/xrack-game/src/perception.rs) shares a spatial grid when at least 32 guards need targets. Workers choose geometric candidates. The ordered combat loop checks that the candidate is still alive and eligible, and searches again if an earlier attack killed it. The [formation planner](../crates/xrack-game/src/squad.rs) can evaluate four or more routes concurrently against one navigation mesh. It validates the full order before committing any slot and preserves the retry queue's age order. Both systems inherit `ComputeBudget::current()` from their enclosing world or schedule.

For CPU tasks that can execute in any order, [`ComputeBudget::for_each_adaptive`](../crates/xrack-ecs/src/budget.rs) measures overlap between chunks, including the last worker's start delay. Two poor dispatches trigger four serial batches. Further unsuccessful probes double the delay up to 64 batches. A successful probe restores normal sharing. A bounded history separates call sites and powers of two of the input length within each budget. The existing `for_each_scoped` path uses the available permits without this feedback.

Choose independent jobs that write to disjoint slots. Reduce the outputs in a deterministic order. A job waiting for a sibling could deadlock when the dispatch runs serially. Ironwood uses this pattern for visibility footprints, and the game runtime uses it for target acquisition and formation routing. The timing feedback never changes the number of simulation steps.

### Where a gameplay change belongs

A skill has three identifiers. The catalog key identifies the ability across edits, the zero-based slot identifies the current binding, and the placement ID identifies the target across a save or replay. ECS entity handles are local to one running world.

| Change | Starting point | Check |
| --- | --- | --- |
| Configure a reusable skill or enemy | [Catalog projection](../crates/xrack-game/src/campaign/catalog.rs) and [kit authoring](game-kits.md) | Materialize a single skill, add a second one, then reorder them |
| Change a hit, cooldown or interruption rule | [Combat](../crates/xrack-game/src/combat.rs), [ability slots](../crates/xrack-game/src/abilities.rs) and [cast timing](../crates/xrack-game/src/brain.rs) | Run the simulation without Studio |
| Add a player command | [GameplayCommand](../crates/xrack-game/src/command.rs), [session dispatch](../crates/xrack-game/src/play/commands.rs) and [HUD projection](../crates/xrack-game-editor/src/play/hud.rs) | Issue it through the player and a project HUD. Replay the accepted command |
| Introduce state that survives a save | [Component declarations](../crates/xrack-game/src/play/declarations.rs) and [migration rules](../crates/xrack-game/src/play/migration.rs) | Load the same scene, then upgrade a save after editing the scene |
| Change how an actor enters Play | [World setup](../crates/xrack-game/src/play/bootstrap.rs) and [actor setup](../crates/xrack-game/src/play/bodies.rs) | Compare level start, runtime spawn and restore |
| Detect a simulation regression | [Input tape](../crates/xrack-game/src/play/replay.rs) and [observed state](../crates/xrack-game/src/play/replay_check.rs) | Change an enemy without changing any player input and check the first differing tick |
| Direct a shot | [Shot edits](../crates/xrack-game/src/view/shots.rs), [Studio sequencer](../crates/xrack-game-editor/src/desktop/sequencer.rs) and [camera sampling](../crates/xrack-game-editor/src/play/views.rs) | Scrub without events, save during playback, restore and let the camera return to gameplay |

For example, a press on the second skill requests slot 1. The session resolves the target once and records the accepted command. The fixed step checks whether it can start and release. If the skill later moves to the first slot, a save upgrade looks up the remaining cooldown by key. A recorded input trial still requests slot 1 in the replayed scene, so a changed loadout can produce a gameplay difference. Use [the appropriate comparison mode](game-readiness.md#record-a-local-input-trial) for that experiment.

Run these checks from the workspace root.

```sh
bazel test --config=fast-ui //crates/xrack-game:game_test //crates/xrack-game-editor:editor_test
bazel test --config=fast-ui //crates/xrack-game-editor:player_parity_test //examples/game-editor:studio_test //examples/game-editor:export_test
```

### Declare a component and its live state

A battery has an authored capacity. Its remaining charge belongs to one running actor. Put both definitions in the module that owns the behavior.

```rust
use xrack_ecs::{Component, Reflect, Schedule, World};
use xrack_game::{GameModule, Plugin, components::{authored, state, Declaration}};

#[derive(Default, Clone, Component, Reflect)]
struct Battery { capacity: u32 }

#[derive(Default, Clone, Component, Reflect)]
struct Charge { left: u32 }

#[derive(Default)]
struct Power;

impl Plugin for Power {
    fn build(self, _: &mut World, _: &mut Schedule) {}
}

impl GameModule for Power {
    const ID: &'static str = "lab.power";

    fn components() -> Vec<Declaration> {
        vec![
            authored::<Battery>("Battery").build(),
            state::<Charge>("power.charge", &["Battery"])
                .initialize_from::<Battery>(|battery| Charge { left: battery.capacity })
                .observe(|charge, add| add(charge.left.into()))
                .build(),
        ]
    }
}
```

Install the same module with `Game::module::<Power>()` or `GameProfile::with::<Power>()`. The component plan registers authored types first, resolves dependencies, then installs the module's callable ports. The prototype contains capacity. New actors get independent charge. Restoring a checkpoint keeps its saved charge. During an upgrade, changing capacity invalidates the old charge and the initializer runs again. The observer includes charge in Studio's gameplay replay check.

| Declaration | Responsibility |
| --- | --- |
| `requires` | Attach required authored components and reject missing dependencies or cycles |
| `version`, `migrate` | Decode older field layouts through the ECS registry |
| `check`, `on_activate` | Check staged values and handle start, restore, upgrade or spawn before scripts observe them |
| `retains_if_unchanged`, `retain_when` | Specify which edits invalidate live state |
| `observe` | Add stable gameplay values to the local replay check in declaration order |
| `on_retire` | Observe successful retirement of a spawned actor after reference checks, children first |

A failed spawn discards the staged entity and its placement. Keep activation callbacks local to the staged component. Use ordinary Rust ownership for resources that must be released when the entire world is dropped. See [the test module](../crates/xrack-game-editor/src/play/lifecycle_tests.rs) for migration and failure cases.

### Find a familiar Godot workflow

See the [Godot 4.8 workflow comparison](game-godot.md) for the differences in lifetime, input sampling, animation, audio, navigation and deployment.

Try [the Field Kit workflow](game-workflows.md) to use scene IDs, paint interactive
prefabs, link a state machine and publish the same project on the Web.

These are starting points for authoring an XRack project. The on-disk
formats remain `.xrscene`, `.xrgame` and `.xr`. A Godot scene or script
requires adaptation. In Studio, select a placement, attach the components
that describe its behavior, then start a separate Play world.

| Godot concept | XRack entry point | Detail to check when adapting a scene |
| --- | --- | --- |
| [Node](https://docs.godotengine.org/en/stable/classes/class_node.html) and [PackedScene](https://docs.godotengine.org/en/stable/classes/class_packedscene.html) | [Entity trees](ecs.md#entity-trees-and-reusable-blueprints) and [prefab overrides](../examples/game-editor/README.md#prefab-override-review) | Store authored references by placement ID. Each Play session creates its own ECS entities. |
| [Signal](https://docs.godotengine.org/en/stable/classes/class_signal.html) | [Typed signals and Rust slots](language.md#typed-signals-and-rust-slots), [visual logic](../examples/game-editor/README.md#xrack-visual-logic) | Connect notifications with `on`. Use a query callback when the caller needs a returned value. The graph edits the same `.xr` source. |
| [InputMap](https://docs.godotengine.org/en/stable/classes/class_inputmap.html) | [InputActions](#named-actor-actions) | Mappings belong to an actor. Route events to an individual player with the actor-specific host methods. |
| [Area2D](https://docs.godotengine.org/en/stable/classes/class_area2d.html), [Area3D](https://docs.godotengine.org/en/stable/classes/class_area3d.html) and [RayCast3D](https://docs.godotengine.org/en/stable/classes/class_raycast3d.html) | [Collisions and sensors](#collisions-and-sensors), [shape editing](../examples/game-editor/README.md#edit-collision-shapes) | Use the physical scene components for world interactions. A layout `Area2D` in a UI tree observes UI geometry. |
| [CharacterBody2D](https://docs.godotengine.org/en/stable/classes/class_characterbody2d.html) | [Top-down or platform movement](#choose-a-controller) | The scene plane is XZ. Positive Z is down on the board. The platform motor shares movement logic with `TileCharacter2D`. |
| [CharacterBody3D](https://docs.godotengine.org/en/stable/classes/class_characterbody3d.html) | [CharacterMotor and CharacterController3D](#choose-a-controller) | Select one owner for desired velocity. Inspect support and resolved velocity after the physics step. |
| [TileMapLayer](https://docs.godotengine.org/en/stable/classes/class_tilemaplayer.html) | [Animated tile maps](#animated-tile-maps-and-sprites) and [platform cells](#platform-movement) | Keep the visible tiles and the collision rules independently editable. |
| [SpriteFrames](https://docs.godotengine.org/en/stable/classes/class_spriteframes.html) and [AnimatedSprite2D](https://docs.godotengine.org/en/stable/classes/class_animatedsprite2d.html) | [Flipbook and frame markers](#frame-timing-and-markers) | Durations are integer simulation steps. Use a named marker to trigger a sound or enable a sensor. |
| [Visibility ranges](https://docs.godotengine.org/en/stable/tutorials/3d/visibility_ranges.html) and [background loading](https://docs.godotengine.org/en/stable/tutorials/io/background_loading.html) | [Predictive chunk streaming](scene3d.md#predictive-streaming) | Select a swept view, reserve estimated bytes and keep an exit margin. The host supplies background file I/O. The margin operates on chunk bounds. |
| [MultiMesh](https://docs.godotengine.org/en/stable/tutorials/performance/using_multimesh.html) and [mesh LOD](https://docs.godotengine.org/en/stable/tutorials/3d/mesh_lod.html) | [Instance pools and GPU detail selection](scene3d.md#instanced-mesh-detail-and-uploads) | Use stable handles for mutable rows and choose automatic simplification at import. Validate the result with the traffic GPU test. |
| [Offline movies](https://docs.godotengine.org/en/stable/tutorials/animation/creating_movies.html) | [Replay and capture](game-readiness.md#export-a-replay-with-synchronized-audio) | One checked simulation produces numbered GPU images, stereo PCM and an optional event trace. |

For a small interaction, start with [the gate](../examples/game-editor/samples/gate.xr).
Give a player `TopDownController` and `InputActions`. Place a gate with
`Appearance`, `Collider2D`, `Area2D` and `RayCast2D`. Make the area wider
than the solid and attach the script. In Play, turn on the collision
overlay and cross the sensor in both directions. Record a take and seek
to the first entry, then branch the input to approach from a different angle.
The trigger must stay active until the last overlapping body leaves.

## Open the standalone game editor

Run `bazel run //:studio` to open the [standalone game editor](../crates/xrack-game-editor/README.md#run-studio) to edit [native scenes](../crates/xrack-game-editor/README.md#native-scenes), Tiled maps, scene hierarchies, prefabs and graphs. It supports local model imports, 3D selection and dragging, checked motion fields, isolated play sessions and desktop export.

To preview a UI, open its `.xr` file in VS Code and run [XRack: Open Live Preview](editor.md#live-preview).

The [reflection example](ecs.md#nested-values-lists-and-component-versions) shows how to register nested values, validate a component schema, edit a waypoint and validate a snapshot. The [editor](../examples/game-editor/README.md#author-a-patrol) uses these APIs for model references and waypoint editing. A list with changed length preserves the entire local list when that instance has diverged from the template. Otherwise matching fields inherit changes independently.

The same editor supports [live inspection and checkpoint recovery](../examples/game-editor/README.md#debug-and-resume). The [typed behavior example](ecs.md#optional-values-choices-and-stable-entity-references) shows optional data and target references. A host can use the component registry independently of the editor.

### Multi-scene projects and playable templates

Use `bazel run //:xrack -- new ../MyGame --template game-3d` for an Orbit Yard
preview, or choose `arena` to create a scene directory for Studio. See the
[shared catalog](../templates/) for the CLI and both editors.

See [Create and play a project](../examples/game-editor/README.md#create-and-play-a-project) for template, export and standalone playback commands. The optional [scene catalog](../crates/xrack-game/src/scenes.rs) stores an ordered list of up to 32 distinct portable file stems and an entry index. Studio uses version 2 catalogs and opens `scene.xrscene` when no catalog is present. A switch prepares the destination before discarding the old preview. Scene-local world handles are never retained across that boundary.

### Check a project before distribution

Use [release checks and gameplay integration](game-readiness.md) to verify all saved levels, rehearse an incremental installation, register native save data, route controls when a player changes seats, and plan paths across streamed regions. The same document lists which checks still require a host or a device.

## Gameplay time, navigation and network presentation

Use `GameSession::set_paused` for a full stop. A debugger can still advance one fixed tick explicitly. For hit stop, a dialogue box or slow motion, call `Realtime::pulse` at the normal fixed frequency and draw even when the pulse returns `false`.

~~~rust
use xrack_game::play::{Pacing, Realtime};

// Freeze combat for two pulses, then run at half speed.
game.pace(Pacing::new(50, 2, true, true)?);
for _ in 0..12 {
    game.pulse()?;
}
game.pace(Pacing::default());
~~~

This advances five world ticks. The two flags keep autoplay film and dialogue running on skipped pulses. Awards and gameplay cues wait for the next world tick. The pacing policy and fractional phase belong to the host. Saves retain elapsed film time and outstanding cues. A replay reissues the presentation advances between fixed steps. It does not reproduce wall-clock delays. A HUD may declare `callback pace(rate: int, hold: int, film: bool, dialogue: bool);`. A rate of zero holds gameplay until the host changes it.

[The lift example](../examples/game-editor/gameplay_test/lift.rs) shows the map and its [actor script](../examples/game-editor/samples/lift.xr). Use up to 64 landings, each with a floor and XYZ position in millimetres, and 64 links per `TraversalMap`. `TraversalAgent.network` identifies the map. Set `goal` to a landing index or `follow` to a placement. The latter picks the closest landing in three dimensions. A destination command clears the follow target.

The planner minimizes wait plus travel ticks. Agents share the next hop for matching requests within one step. Closing a door blocks entry and cancels a pending wait. A rider already in transit reaches the next landing. Only one controller should own the root transform. A traversal route cannot drive a rigid body or a character motor. For free movement on one floor, use the existing navigation mesh and controllers.

Use `StateClient::poses().sample(id, fraction, max_distance, max_ticks)` to draw remote movement between the two latest accepted snapshots. The fraction is clamped to the interval. A new parent, prototype, large jump or long gap snaps to the latest position. A hidden actor disappears immediately. `state()` and `sync()` retain the authoritative coordinates.

## Runtime services

### Planar dynamics

Use the reflected `RigidBody2D` component with `Collider2D`. Both the Studio collision overlay and runtime casts use its circle, rectangle or capsule footprint. Fixed bodies remain still. A kinematic body follows an authored track or controller. A dynamic root receives impulses, contacts, damping, optional gravity and continuous collision detection. Only one system can own its transform. Do not add the 3D rigid body component to the same actor.

The [planar solver](../crates/xrack-game/src/physics/planar/dynamics/mod.rs) maps scene XZ to the XY plane used by the XRack `PhysicsWorld2D` component. It uses the same Rapier backend and axis locks, with its own solver space for planar contacts. Units in the scene are metres. Footprint dimensions and offsets in the inspector are centimetres. A positive scene yaw maps to negative planar roll. The visual Y coordinate stays fixed.

Add `Joint2D` and select another rigid actor through its `target` field. At least one endpoint must be dynamic. Fixed, hinge, slider and distance constraints are supported. Hinge limits and speed use degrees and degrees per second. Linear limits and speed use metres and metres per second. The anchor offset is relative to the target at attachment. Distance constraints connect both origins. Set motor force to zero to stop driving a hinge or slider.

Actor scripts can bind the reflected methods `apply-impulse-2d(x: float, z: float)` and `set-joint-motor-2d(speed: float, force: float)`. A pending impulse survives a checkpoint and is consumed on the next enabled step. In a Rust host, `PhysicsBridge::joint_2d` returns the live endpoints, position and impulses. Studio draws the authored anchor when editing and the live constraint during Play.

### Motion and display timing

Call `Player::sample_at` and `AnimationLayers::sample_at` with the same fractional tick as `GlobalTransform::sample`. Discrete marker and combat events run once on the simulation clock. [Motion composition](../crates/xrack-game-editor/src/motion/compose.rs) selects graph clips, root-motion and matching cursors, blend spaces and masked layers. Studio and the touch player use the same [constraint solver](../crates/xrack-game-editor/src/motion/constraints.rs) to fit feet to terrain. Airborne and riding characters release ground contacts without disabling upper-body controls.

Use the [native GameRuntime](open-world.md#unified-native-game-runtime) to coordinate ECS steps, asynchronous cell lifetimes, lazy GPU batches and diagnostics. The [editor play session](../crates/xrack-game-editor/src/play/mod.rs) uses the same host with a physics bridge. For native and GPU geometry queries see [world picking and shadows](gpu-world.md#shared-picking-and-shadow-casters).

- Start with the [fixed-step game loop and plugins](ecs.md#game-loop-and-plugins). Use [server inputs and client correction](ecs.md#server-inputs-and-client-correction) when the game owns a network transport.
- [SpatialGrid](../crates/xrack-game/src/spatial.rs) returns stable key order even as actors move between buckets. Ironwood updates moved actors immediately to preserve turn order. `SceneIndex` reuses a grid across XZ views and ticks. Pose changes refresh moved entries. Changes in instance or global transform membership trigger a rebuild. Expand view bounds by the largest visual radius. It filters object centers before rendering and does no GPU occlusion testing.
- For multiple agents heading to the same target, `NavGrid::flow_toward` builds one reverse shortest-path field. The sweep callback uses the forward direction even on one-way edges. Agents share a field only when terrain and clearance agree. Rebuild after occupancy changes. `next` yields a cell center or `None` for unreachable starts.
- [AssetDatabase](../crates/xrack-assets/src/database.rs) maps stable logical names to source files, dependencies and revisions. `AssetServer<T>` returns typed handles and supports invalidating all users of a changed input. Old leases remain valid until dropped. The host detects file changes and requests replacements. Manifest paths must be relative to a project root.
- [TerrainStream::update_async](../crates/xrack-assets/src/terrain.rs) accepts a prioritized set of cells, a launch limit, a byte estimate and a loader. Poll again on subsequent frames, even with a zero launch limit. Removed cells cancel their scene tokens. In-flight bytes remain reserved until the job exits. Use `set_runtime` on the stream, asset server and ECS schedule to share the same native Tokio runtime. Standalone hosts can use automatic runtime selection. On WebAssembly preload runs inline.

### GPU instance compaction

[Automatic native rendering](gpu-world.md#automatic-native-instance-rendering) runs the entire visibility query, stable compaction and indirect color draw on the GPU for compatible opaque scenes from 3,072 instances across multiple material runs. The renderer keeps host visibility for other batches. For large fragmented color batches the GPU can gather visible rows from the resident vertex buffer. The host supplies one mask and one output offset per 32 source rows. A compute pass counts preceding set bits for a stable destination, preserving original draw order across workgroups. It never reads GPU counts back to the CPU.

The host-mask gather thresholds are 1,024 source instances and 256 compacted instances. Contiguous visible ranges draw directly. Small batches, devices without suitable compute limits, retained offset views, custom instance data and packed lightmap streams keep the existing CPU path. `SceneDrawStats` reports `gpu_instance_compactions`, `gpu_compacted_instances` and `gpu_compaction_mask_bytes` separately from vertex upload bytes. These counters measure transfer volume and work submitted, without implying a frame time improvement.

## Author a continuous world

The [streaming controller](open-world.md#coupled-streaming) coordinates asynchronous data loading, owner-thread mounts and delayed retirement with the ECS partition. For multiplayer hosts see [network checkpoint ownership](live-sessions.md#network-checkpoint-coordinator).

The optional [xrack-game](../crates/xrack-game/src/lib.rs) library works with ordinary Rust games and XRack hosts. Its [map module](../crates/xrack-game/src/map/mod.rs) uses a finite, orthogonal Tiled JSON map containing a single point object layer. A point has a positive ID, a class and pixel coordinates. Its class is taken from `class` or `type`. Positions round to integral pixels. The top left is the origin. Game code determines the conversion to world units and the meaning of each class.

The Tiled adapter bounds input to 2 MiB and 8,192 points. Native [indexed scenes](../crates/xrack-game-editor/README.md#indexed-scene-files) have a 128 MiB limit and up to 262,144 objects. Shifted layers, external object templates and tile objects are unsupported. The [stage editor](editor.md) handles grid games with a different tile and marker format. Arbitrary Tiled projects with hand-drawn tile layers cannot be round-tripped by this point loader.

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

Use [system sets and stages](ecs.md#stages-system-sets-and-timing) to define update order and inspect per-system elapsed time. The [entity tree](ecs.md#entity-trees-and-reusable-blueprints) preserves map hierarchy, and [keyed replication](ecs.md#keyed-state-replication) supports transferring selected component values and their relationships to a second world.

The [typed systems and events guide](ecs.md#typed-systems) shows how to declare component access, schedule parallel work and observe a completed action from several systems. A [fixed-step lifetime](ecs.md#temporary-entities) can retire a projectile automatically or notify the game to clean up a summoned unit. Keep the event rotation and lifetime updates on the simulation clock so pause and playback follow the same rules.

[NavGrid](../crates/xrack-game/src/navigation/mod.rs) samples a continuous plane. Configure its origin, dimensions and step. Stamp circular obstacles with their radius plus agent clearance. Supply a terrain predicate and a swept edge test. `path_toward` uses the existing runtime Grid A* search and can return a partial path. Check the destination explicitly. `reachable` and `near` check connected areas and interaction distance around occupied goals. [Ironwood navigation](../examples/ironwood/routing.rs) also handles formation placement and local steering.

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

[Scene authoring](../crates/xrack-game/src/authoring/mod.rs) stores shared definitions and instances. `map.capture_prefab(name, &ids)` captures point classes and offsets relative to a common origin. `instantiate` creates fresh object IDs. `translate_group` moves the origin and all children together. Editing a member directly overrides its offset or class. `apply_prefab` updates matching defaults in the other instances, preserving independently overridden fields. `reset_instance` reapplies the defaults and `map.scene.detach` removes the link. Removing a member detaches its entire instance.

A map stores arbitrary-depth parent edges independently of prefab membership. Use `WorldMap::reparent` to keep world positions, `hierarchy` for parent-first order and `move_subtree` for atomic movement. Removing a parent promotes its direct children to roots. Capture a subtree in hierarchy order to keep its edges when instantiating. A point can belong to only one shared definition at a time. The [World Inspector](editor.md#editing-prefab-hierarchies) edits hierarchical DSL prefabs. For runtime ownership and physics, use [SceneBridge](ecs.md#scene-lifetime). The map file embeds authored terrain and prefab metadata in a Tiled string property called `xrack.scene.v1`. Preserve the property and referenced IDs when editing in another tool.

## Shared fixed-step sessions

[`GameSession`](../crates/xrack-game/src/session.rs) lets a headless `GameApp`, native `GameRuntime` and Studio play session use the same absolute tick and pause contract. `drive_to(target, limit)` checks the catch-up window before starting and stops at a pause or breakpoint. `step_checked()` explicitly advances one step and verifies the clock. A host should take its own checkpoint at the same boundary as the scene and restore both before continuing.

A [fixed step](../crates/xrack-game/src/play/tick.rs) consumes recorded input, prepares movement, runs the ECS schedule, dispatches actor events and script writes, then observes the committed state. The [gameplay preset](../crates/xrack-game/src/modules.rs) installs combat timers, decisions, weapon contact, animation transitions and feedback in the same order for native and authored worlds. A host supplies its own controls, movement and resources through `SystemHooks`.

Use `run_steps` for a bounded batch with a callback after each committed tick, including the tick that hits a breakpoint. Native and browser players use `FramePlan::player` to calculate at most eight fixed steps per rendered frame. Explicit debugger steps still advance while paused.

[Motion composition](../crates/xrack-game-editor/src/motion/compose.rs) selects a cinematic clip first, then a matching attack clip, then normal animation. Placement keys can independently override position, yaw, scale and visibility. Attack root correction applies only when displaying the attack without a placement override. Health, cooldowns and AI continue on the simulation clock. Scrubbing a sequence previews the pose without advancing that clock.

## Measure the fixed-step guard workload

Run the optimized CPU workload on an idle host.

```sh
bazel run --config=fast-ui //crates/xrack-game:bench -- --guards
```

Each ten guards share a stationary target. Groups are 50 world units apart. The guard brains acquire a hostile, approach and select between two attacks with independent cooldowns. The harness warms up for 30 fixed steps, times 180 more at a 20 ms simulation step and prints the cast count, P50, P95 and P99 in microseconds and the number of steps above budget. A minimum cast count guards against accidentally measuring an idle scene. Repeat the binary several times without concurrent compilation.

This workload measures the headless ECS and direct steering. It excludes obstacle planning, projectiles, script execution, rendering, presentation and audio. For the smaller scenario with a navigation mesh and projectile attacks, follow the [two-guard Studio walkthrough](game-kits.md#give-an-enemy-skills-and-a-territory).

## Animation-driven melee

Use the built-in [GameAttack](../crates/xrack/ui/attack.xr) for window-owned 2D or 3D scenes such as [Motion Strike](../examples/relay-outpost/motion-strike.xr). Studio and Rust ECS hosts can attach an [attack track](game-kits.md#connect-a-melee-attack-to-an-animation) to a skill. The track shares the character controller and combat services with the rest of the world. Use `CombatPlugin` before `BrainPlugin`, then add `AnimatorPlugin` for pose playback. The default Studio profile installs all three.

## Gameplay and rules

### Equipment, rewards and presentation cues

Attach `Inventory` to an actor with `Attributes` and put `LootTable` on an opponent. The table selects a weighted reward using its seed, the simulation tick and the defeated placement ID. Keep placement IDs stable across replay. Each item ID identifies a single definition and bounded stack. A nonzero equipment slot can hold one equipped item. Equipment bonuses contribute to skill power and armor once per equipped stack. Unequip before removing the last copy. `transfer` validates both inventories before committing.

`QuestLog` stages accept defeats, casts or successful collection of a particular item ID. Completing a stage can award a named `Facts` entry that a `Sequence` can use to start dialogue or a camera track. One actor completes at most one stage per tick. A rejected inventory grant produces a failed Rust `LootEvent` and gives no collection credit.

Attach `Feedback` to map footfalls, skill casts, animation markers, damage and defeats to a pair of game-owned sound and particle IDs. Zero disables the respective output. Register `FeedbackPlugin` in custom apps. During extraction it emits `FeedbackEvent` with the committed pose and tick. A game can resolve the sound ID to a voice and use `Mixer::enqueue_feedback` for sample scheduling, and route the particle ID to its GPU effect assets. The host provides the audio device and asset mapping.

### Share skills and synchronize feedback

Add a Skill and Attributes to a source placement. Add Skill, Attributes and SkillLink to each caster. Set `SkillLink.source` to the source placement. A caster uses its own target and can override strength, mana cost, cooldown, range and duration by enabling the corresponding `local_*` flag and editing its Skill. An attached EffectChain replaces the inherited chain. The source must have an independent Skill. Studio rejects cycles and unresolved sources before starting a session. In Rust, `CombatPlugin` binds references and `combat::equipped_skill` reads the effective settings. A stale link prevents charging the caster.

Add CueTrack to an actor with Animator and Feedback. Each MotionCue targets a pose, an optional graph node (zero matches any), a frame and a repeat period. Period zero fires once. Sound and particle IDs use zero to disable that channel. The animation cursor drives the track through the existing feedback event stream. Use `Mixer::set_paused(true)` to emit silence without advancing the sample clock. After restoring a checkpoint call `Mixer::rewind(tick, step)` to discard obsolete voices and delay tails before scheduling new events.

### Status rules, equipment and cast timing

The [ability policy](../crates/xrack-game/src/rules.rs) is available as the reflected `AbilityPolicy` component on a Skill owner. A linked skill inherits its source policy unless the caster has its own. Required and blocked tags test the caster. Immunity, dispel and grants apply to the target. Use `Tags` to set permanent keys or inspect timed grants. Matching respects whole path segments, so `immune` matches `immune.fire`. Grants support replacement, duration refresh and up to 64 accumulated expirations. The fixed simulation clock drives expiry.

`Modifiers` changes power, armor, strength, cooldown, mana cost and named stats used by chained effects. A nonzero item ID requires that item to be equipped. A tag multiplies the contribution by the active stack count. Add all flat contributions to the base, then apply the sum of percentages once. Negative totals and negative multipliers clamp to zero. For example, 5 base power plus 4 from an item and two +3 stacks with +10 percent each gives 18. Modifiers leave the authored base value intact.

Add `CastTiming` to the caster to delay a command. `windup` counts fixed ticks until release. The release step checks target life, range, policy, mana and cooldown before applying any effect. With `interrupt_on_damage`, damaging the caster cancels the pending command. Explicit cancellation is available through `brain::cancel_cast`. Only a successful release spends mana, applies the cooldown and sends the cast signal. Recovery blocks new casts when timing is enabled. Callers using the low-level `combat::cast` directly request immediate execution.

### Keep one simulation step in flight

Native hosts can use `xrack_game::session::StepWorker` with a Tokio runtime handle. Supply a factory that creates the thread-local simulation and a closure that advances it from a command and returns an owned snapshot. Only commands and results must be sendable. `submit` rejects an additional command until the previous result is collected. Keep the returned input for the next step or coalesce it according to game rules. `receive(Duration::ZERO)` polls. A timeout leaves the request outstanding. A failed step stops the worker. Drop the worker before shutting down the runtime.

Only overlap steps whose input is already available. The [city benchmark](gpu-world.md#grounded-crowd-workload) sends a fixed AI step after each GPU submission and samples the camera just before rendering. Interactive games must deliver gameplay commands before the step they affect.

### Character motion and decisions

`Blackboard` stores 32 named-by-index flags and an optional decision interval. Both the rule list and decision graph can test `Remembered` and `HasItem`. Staggering uses stable placement IDs. With a `CharacterMotor`, AI supplies planar velocity to the physics step and the controller writes the final pose. Do not combine that setup with a second movement controller. A zero `step_height` is useful for flat surfaces with crowded capsules. Leaving it unset restores the automatic quarter-height stair sweep. Enable `step_requires_support` to start stair sweeps only after the character has landed on a rigid body. Jumping, walking off a ledge and teleporting suspend this option until support returns. A character standing on a crowd member cannot use it as a step.

With `step_requires_support` enabled, small scenes containing only fixed boxes also skip stair sweeps outside the reach of any higher surface. `PhysicsBridge::set_simultaneous_characters(true)` opts large, independent crowds into a common start-of-step query snapshot. The ECS Tokio workers can then process capsule motion in parallel. Avoid this option when characters stand on and carry each other. Dynamic bodies, other kinematic bodies, per-hit reports and small groups retain the sequential path.

`SquadNavigation::set_replan_budget` limits follow-up route searches to 1 through 64 per step. The default is eight. Older requests run first. After 30 steps without waypoint progress a route is replanned. Unreachable members wait 15 steps before retrying. `stats()` reports searches, blocked paths, queued members, longest wait and stalled members. Initial formation commands still validate every assignment together.

Attach `FollowCamera` to a tracked entity. After simulation, pass the previous camera distance and elapsed time to `PhysicsBridge::follow_camera`. The sweep ignores the tracked body's collider and sensors, retracts on contact and smooths the return. Retain the returned distance per camera. The host chooses when to apply the eye and focus to an active view.


The [gameplay module](../crates/xrack-game/src/gameplay.rs) exposes four fixed-step services. Use `Ability::check` for command feedback and `commit` after validating the caster and target. Store custom costs and cooldowns in `map.scene.abilities`, keyed by a stable game-defined name. The game must validate allowed keys and numeric ranges. `Effects<K>` supports replacement, strongest-wins refresh and capped addition, with ordered expiry. `Trigger` counts events or an uninterrupted condition and latches completion. A reactive `Behavior` tree evaluates guards in priority order on every decision step. Keep persistent observations in the game blackboard.

[Ironwood](../examples/ironwood/tactics.rs) uses these services for unit tactics, timed buffs, maintenance and mission progress. Its [commander](../examples/ironwood/director.rs) uses a reactive selector for defence, scouting and attack waves. The [new recording header](../examples/ironwood/link.rs) distinguishes gameplay rules from map encoding. IW11 records the stronghold and campaign rules. The reader accepts IW10 and unprefixed layout recordings under their original rules. Two-player sessions use a separate bounded TCP input exchange. See [duel setup](../examples/ironwood/README.md#two-player-matches).

### Layered motion and clothing

Add AnimationLayers to an actor with Animator. Each track samples an existing clip at a percentage speed. An empty root selects the entire skeleton. A joint selector limits the contribution to a subtree. Choose additive, override or blend and specify the weight in percent. A pose trigger restarts on entry into its state. Without a trigger the track uses the absolute simulation tick. Start, duration and fades are in ticks. A zero duration has no end and requires zero fade-out. Studio checks named clips and joint roots on the model. The base blend and any space layers are resolved before overlays. The runtime accepts up to 16 layers total.

Continuous looping layers with a pose trigger and zero duration follow
the base player's crossfade between distinct poses. The outgoing layer
keeps its own time while its weight drops. The incoming layer starts at
the new pose clock. Both use the same fractional tick and smoothstep
curve as the base transition. The layer's own fade envelope multiplies
this weight. Timed cues start immediately. Untriggered tracks keep the
absolute simulation clock. Attack overrides, same-pose restarts and
zero-length transitions skip the crossfade.

The Rust host can attach a [ClothPanel](../crates/xrack-game/src/motion/cloth.rs) between moving joints. Supply both anchors and character collision capsules in a common coordinate system. The CPU solver uses structural and diagonal distance constraints, substeps and damped contact response. Pass its mesh to the Scene3D host for GPU rendering. The host supplies the two animated joints, collision shapes, wind acceleration and presentation timing.

```rust
use xrack_game::motion::{CapsuleContact, ClothPanel};
let pins = [[-0.2, 1.6, 0.0], [0.2, 1.6, 0.0]];
let mut cape = ClothPanel::new([12, 16], pins, 0.8)?;
let torso = CapsuleContact {
    start: [0.0, 1.0, -0.1], end: [0.0, 1.5, -0.1], radius: 0.16,
};
cape.advance(1.0 / 60.0, pins, [0.0, -9.81, 1.0], 0.0, &[torso])?;
let model = cape.mesh([0.6, 0.2, 0.1])?;
```

### Character motion and vehicle seats

Studio and the standalone player share [motion matching](../crates/xrack-game/src/motion/locomotion.rs) at fixed-step boundaries. The solver compares measured velocity with intended motor speed and preserves foot support when selecting a clip. Checkpoints retain the selected clip, time, normalized phase and planted-foot mask. Search indexes are reconstructed from the library. A custom Rust host calls `motion::update_matching` after transform propagation and animation state changes. Studio releases ground locks when airborne or seated while preserving other rig targets.

For a vehicle, add Vehicle and Cabin to a root placement. Add CharacterMotor to each rider. Each cabin accepts up to 16 seats with local center and exit coordinates. The exit specifies the center of the upright capsule. Seat zero controls steering, throttle and braking.

```rust
session.board_actor(player_id, truck_id, 0, 3.0)?;
session.drive_actor(player_id, 0.6, -0.1, 0.0)?;
// Advance the normal fixed-step simulation before testing the exit.
session.dismount_actor(player_id)?;
```

The session methods accept stable placement IDs. [PhysicsBridge](../crates/xrack-game/src/physics/seats.rs) provides equivalent lower-level APIs for ECS entities. Boarding cancels pending casts and removes the independent capsule. A passenger follows the vehicle's post-physics pose. A dismount tests the capsule at the exit against the last committed physics state. An obstructed exit keeps the seat occupied. The capsule is recreated on the next fixed step after a successful exit. A vehicle with a disabled or departed driver brakes automatically.

### Component-driven actions and animation

[CombatPlugin](../crates/xrack-game/src/combat.rs) initializes missing `Vitals` from `Attributes` and advances cooldowns, regeneration and timed effects before decisions. A cast validates the actors, range, mana and cooldown before consuming resources. Damage adds power and empowerment, subtracts armor and then consumes the shield. Healing is capped by maximum health. Shields stack up to maximum health. Empowerment retains the strongest value. Cast and defeat events carry world-local entity handles. Games can call `combat::cast` directly or queue `CastOrder` for the next simulation step.

[BrainPlugin](../crates/xrack-game/src/brain.rs) evaluates ordered rules with the shared reactive `Behavior` selector and sequence implementation. It compiles a plan on first use and rebuilds it after rule edits. Conditions read the last committed global transforms. Tasks run in entity creation order. A manual cast takes precedence over AI for one step. The editor disallows competing autonomous movement controllers on the same object. Selection changes emit `RuleChanged`.

[AnimatorPlugin](../crates/xrack-game/src/animation/mod.rs) resolves the pose after movement and physics. Fallen, hurt, cast, travel and idle are checked in that priority order. `Player::sample` returns outgoing and incoming clip names, local times and a smooth blend weight for `Model3D`. `AnimationEvent` reports transitions, strides and per-action cues from fixed ticks. Register `Vitals`, `Decision`, `CastOrder` and `Player` in the save registry to continue an in-flight action. Cached behavior plans are rebuilt on demand.

### Connected decisions, skill effects and formation movement

Use [the graph API](../crates/xrack-game/src/graph/mod.rs) to validate node identities, endpoints and ordering. `Graph::from_rules` and `Graph::from_animator` convert the built-in presets. The two graph components take precedence over their presets. When using a motion graph, sample its clip names and blending through `Player::sample_graph`. The editor offers a [node canvas](../examples/game-editor/README.md#connected-behavior-and-animation-graphs).

Behavior evaluation starts at the entry node. Selectors and sequences stop as soon as the result is known. A shared node runs at most once per decision. Condition and action availability predicates must be pure. Put gameplay effects in the selected action. Skill eligibility and range checks are reused only within the current decision.

The animation system indexes reachable transitions in authored order, including cycles. A later edge with the same pose test or a weaker priority and a later timer can be skipped when an earlier edge always wins. The editor retains all authored edges. A restored player in a disconnected state can still follow its original transitions.

Both native systems use [schedule-local plans](../crates/xrack-game/src/graph/cache.rs) keyed by entity. The ECS change cursor refreshes edited graphs and discards stale plans after removal or world replacement. For `.xr` callback and enum optimizations see [game decisions and queries](architecture.md#game-decisions-and-queries).

Attach `StatSheet` and `EffectChain` to the caster for composable skills. Named values use the base plus bonus, scaled by one plus the percentage modifier. A lookup must resolve to a unique entry. All secondary effects are resolved before any resource debit. One `SkillActivation` event records the cast. The effect stream reports each outcome separately. Effects targeting an already defeated actor are skipped.

[SquadNavigation](../crates/xrack-game/src/squad.rs) combines the native navigation mesh with the planar crowd solver. Bake the field for the level's XZ extents and passability mask, issue one order to the whole group and run `step` once per fixed tick. Register `SquadGoal` for save games. This planner handles planar actors with a shared clearance radius. Height and off-mesh traversal require an application-specific controller.

### Campaign objectives

Store an ordered list of `xrack_game::objectives::Mission` in `map.scene.missions`. Each stage specifies an objective key, a target and a gold reward. Create a separate `Campaign` for each side. Call `advance` with the current measurement. Only the transition that completes a stage returns a reward. Keep counters for the active stage in the game state and reset them at that transition. Ironwood validates the five supported objective keys, reachable ranges and a six-stage limit in [realm.rs](../examples/ironwood/realm.rs). The encounter controller samples the objectives after combat and territory capture.

## Test a map without rendering

```sh
bazel run //examples/ironwood:simulate -- --map forest --export-map "$HOME/woodland.tmj"
bazel run //examples/ironwood:simulate -- --map-file "$HOME/woodland.tmj" --ticks 0
bazel run //examples/ironwood:simulate -- --map-file "$HOME/woodland.tmj" --seed 42 --bot hard --ticks 2400
bazel run --config=fast-ui //examples/ironwood:studio -- --map-file "$HOME/woodland.tmj"
bazel test //crates/xrack-game:game_test //examples/ironwood:simulation_test
```

Ironwood stores one bank of a symmetric scenario. The [scenario validator](../examples/ironwood/maps.rs) checks initial armies, resource access, camp footprints and navigable approaches. Use [Studio](../examples/ironwood/README.md#author-a-melee-match-in-xrack-studio) to edit a map before running it.

Use [interaction tests](../examples/ironwood/interaction_test.rs) to check the interpreter, generated UI, gestures, file conflicts and replay. Use [GPU tests](../examples/ironwood/gpu_test.rs) for rendered output. Headless simulation alone does not measure graphics performance or validate cross-platform networking.

### Dialogue, cameras and input profiles

Use `Sequence` with a `Cue::Choice { prompt, accept, decline }` beat. Set duration to zero and leave its condition empty. The two distinct forward destinations are one-based. The destination after the final beat ends the track. Use a preceding conditional beat for a fact check. A skip stops at the choice, and a checkpoint taken while waiting restores the same prompt. The desktop and portable hosts use the lowest pending placement ID and guard replies with the current zero-based beat. Consequences such as an Award execute on the next fixed step.

Attach `FollowCamera` to the player spawn to use the physics boom during Play. It retracts when obstructed and recovers according to the authored speed. The viewport and ground selection use the same perspective rig. An invalid or degenerate boom falls back to the normal view.

`PlayerControls::bindings` lists the active physical-to-action pairs of a context. `rebind` can reject a conflict, replace the destination or swap two keys. Failed edits preserve the previous map. Successful edits release previously held actions at the next consume. Use `save_profile` and `load_profile` for portable bindings without transient pressed states.

### Named actor actions

Use [Game data → Input actions](../examples/game-editor/README.md#configure-local-controls)
to attach `InputActions` to an actor. A single component describes up to
63 named actions. Each has two logical keys, a positional gamepad button and
an optional movement direction. Names are case sensitive. Keyboard letters
ignore ASCII case and a literal space maps to `Space`. A key, button or
direction can belong to only one action in this component. Keep both keys
empty for a gamepad or host-only action.

Declare the ports you need in the existing `ActorLogic` component.
The [actions fixture](../examples/game-editor/samples/actions.xr) forwards
an axis to a physics character and reacts to a named interaction.

~~~xr
callback action-strength(name: string) -> float;
callback action-axis(negative: string, positive: string) -> float;
callback action-vector(left: string, right: string, up: string, down: string) -> vector3d;
callback action-held(name: string) -> bool;
callback action-pressed(name: string) -> bool;
callback action-released(name: string) -> bool;
callback input-movement() -> vector3d;
signal action-changed(name: string, down: bool);
~~~

In a Rust host, install `ActivityPlugin`. Deliver events to the chosen
actor's `InputActions` using `key`, `gamepad`, `stick` or `action`.
The Input stage consumes the mix once per fixed step. Read `frame()` in later
systems, or use `held`, `just_pressed` and `just_released` by name. Each bit in
`GameInputFrame` corresponds to the authored row order. Preserve that order
when replaying a recorded frame. Multiple devices holding the same action
produce one press and the last release. Repeated transitions in a step
coalesce to one press and one release, with the final edge matching the
held state. A tap between ticks therefore delivers both edges. The gamepad
dead zone is radial. XZ movement and XY look have unit length or less.

The [action chain](../examples/game-editor/samples/action-chain.xr) uses all three queries in one actor. Rust callers use `InputActions::strength`, `axis` and `vector`. Queries read the last committed sample. A direction projects the mixed XZ movement onto its assigned axis. It can be fractional. Other actions return 0 or 1. An unknown action returns 0. Use `has-action` when an unknown mapping is an error. The vector has length at most one, so diagonal movement has no speed bonus. The mixer has already applied the stick dead zone. The Rust result is `[x, z]` and the script result is `Vector3D.new(x, 0.0, z)`.

The Studio session routes unaddressed input to all actors with this component.
For local multiplayer use `Session::input_key_for`, `input_gamepad_for`,
`input_action_for` or `input_stick_for` with a persistent scene object ID.
Send a controller disconnect to the same player that received the press.
These methods reject live input during replay, while paused or when the
target has no bindings. The host owns device assignment.
`release_all()` drops pending taps and resets axes. It releases previously
sampled holds on the next tick. Focus loss, pausing and player suspension
call it automatically. Only the mapping enters the scene and save.

### Choose a controller

Select a root actor and give it one source of movement. The following
components are registered in the Studio game profile. They also work in
headless Rust applications. The script examples are ordinary `.xr` actor
components. Attach their required ECS components before binding the scripts.

| Game view | Attach | Behavior |
| --- | --- | --- |
| Top down | `InputActions`, `TopDownController` | Walk or slide in XZ, follow exact point orders and replan around props. Manual movement cancels a point order. |
| Side view | `InputActions`, `PlatformController2D` | Move horizontally, jump, climb, drop through a ledge or ride a moving platform. The board projects X to the right and Z down. |
| 3D | `CharacterMotor` | Drive a vertical capsule with a Rust system or [character.xr](../examples/game-editor/samples/character.xr). That script also needs `Appearance` and `InputActions`. |
| Local 3D player | `CharacterController3D` | Automatically attaches `InputActions` and `CharacterMotor` through the profile. Provides movement acceleration, heading and a named jump action without a movement script. |

Studio advances at 50 Hz. The input driver samples the current step.
Script callbacks issued after physics affect the next step. A direct
character order drives the capsule's requested velocity. A wall can prevent
the character from reaching the destination. Use `read-velocity()` for the
request and `real-velocity()` for the displacement per second.

The character can jump shortly before landing (buffer) or after walking
off a ledge (ground grace). The defaults are 120 and 80 milliseconds.
Set `options.air_jumps` to 1 for a second jump. Set nonzero wall slide and
push speeds for wall moves. A negative slope limit is invalid in Rust.
Studio maps −1 in the step, snap and slope fields to `None`. The motor
remembers support, the velocity inherited from a platform, jump progress
and any outstanding jump request in checkpoints.

| `CharacterMotor` actor API | Meaning |
| --- | --- |
| `set-velocity(vector3d)`, `request-jump(float)`, `release-jump(float)`, `set-climbing(bool)` | Velocity and launch speed are in metres per second. The release factor in [0, 1) shortens a rising or buffered jump once. |
| `is-on-floor()`, `is-on-wall()`, `is-on-ceiling()`, `is-wall-sliding()`, `is-climbing()` | Boolean motion state. |
| `floor-id()`, `jump-count()`, `air-jumps-left()` | Integer support ID or counters. Zero is also the ID of the generated ground. Check `is-on-floor()` separately. |
| `character-wall-normal()`, `carried-motion()`, `real-velocity()` | World vectors. The carried displacement is per step. |
| `jumped(kind: string, count: int)`, `landed(speed: float, id: int)`, `floor-changed(grounded: bool, id: int)` | Transitions. The kind is `ground`, `air` or `wall`. Landing speed is the preceding downward speed. |
| `ceiling-hit()`, `wall-slide-changed(sliding: bool, normal: vector3d)`, `character-hit(id: int, normal: vector3d)` | Enable hit reports for individual shape contacts. |

### Collisions and sensors

`CollisionLayers` has two 32-bit values. A new actor occupies layer 1
and scans all layers. Bit zero represents layer 1. For example, a player
on layer 2 and a gate on layer 1 can use these settings.

~~~rust
use xrack_game::physics::CollisionLayers;
let player = CollisionLayers { layer: 2, mask: 1 };
let gate = CollisionLayers { layer: 1, mask: 2 };
assert!(player.collides(gate));
~~~

Solid collisions require both masks to include the other actor. A detector
only needs its own mask to include the target. Disable `monitoring` to
stop receiving overlaps or `monitorable` to hide an area from observers.
A sensor excludes its own actor and never blocks movement.

The [2D gate](../examples/game-editor/samples/gate.xr) uses `Appearance`,
`Area2D`, `Collider2D` and `RayCast2D`. Give its area a larger footprint
than the solid. When the first player enters, the script disables the solid.
It waits for the last player to leave before closing the gate.
`set-pose(yaw, scale)` updates persistent appearance. The existing `pose`
signal supplies a visual override for the current frame.

| Detection | Actor API |
| --- | --- |
| Bodies | `body-entered(id: int)`, `body-exited(id: int)`, `body-crossed(id: int)`, `body-count()`, `body-at(index)`, `overlaps-body(id)` |
| Areas | `area-entered(id: int)`, `area-exited(id: int)`, `area-crossed(id: int)`, `area-count()`, `area-at(index)`, `overlaps-area(id)` |
| Participation | `set-monitoring(bool)`, `set-monitorable(bool)`, `set-solid-enabled(bool)` on `Collider2D`, `set-collision-layers(layer, mask)` on `CollisionLayers` |
| Probes | `ray-hit()`, `ray-is-area()`, `ray-id()`, `ray-distance()`, `ray-point()`, `ray-normal()`, `ray-changed(previous: int, current: int)` |
| Probe exclusions | `exclude-ray-parent(excluded: bool)`, `set-ray-exception(id: int, excluded: bool)`, `has-ray-exception(id: int)`, `clear-ray-exceptions()` |
| Top-down movement | `ground-velocity()`, `slide-count()`, `wall-normal()`, `slide-collision(id: int, normal: vector3d)`. The ID is zero for terrain and map edges. |

`Area3D` and `RayCast3D` use the same area and probe names with a
`-3d` suffix, as shown in [sensors.xr](../examples/game-editor/samples/sensors.xr).
`aim-ray(x, z)` takes two integer centimetre offsets. `aim-ray-3d(target)`
takes a local displacement in metres as a `vector3d`. Probe distances are
in metres and their points are world positions. A positive radius sweeps
a circle or sphere. Use the hit flag to distinguish a miss from a ground hit.

Every probe ignores its own actor. It also skips its direct parent by
default. Reparenting changes the automatic exclusion. The separate
`filter.exceptions` list stores positive placement references. Excluding
an object skips both its solid and its sensor. The nearest remaining match
wins. The explicit list can be cleared while keeping the parent rule.
An edit takes effect on the next physics sample. The previous result
stays readable until then, including after a checkpoint restore.

In a Rust host, call `probe.filter.set_exception(id, true)?` to exclude a
placement, or pass `false` to include it again. The operation is idempotent.
Use `Space2D::cast_matching` for a one-off cast with a custom predicate.
The [scan example](../examples/game-editor/samples/scan.xr) expects
`InputActions`, `Appearance`, `RayCast2D` and `RayCast3D`. Hold the
interaction action to scan past the current objects. This example owns
the exception lists and clears them on release.

Area member indices start at zero and return a stable scene ID, or zero
for an invalid index. Rust events also retain generation-checked handles.

Membership is sampled at a fixed step, including while the actor is off
screen. A complete traversal between two outside endpoints emits one
`crossed` event. The sweep covers translation. Rotation, shape replacement
and filter edits use the endpoint geometry. Checkpoints retain the previous
observation so a script changing a mask at the end of a tick still receives
the pending transition after loading.

Native hosts install `AreaPlugin` for planar queries and use
`PhysicsBridge` for 3D sensing. `Space2D::capture` builds a standalone
snapshot. `Space2D::with_current` reuses the per-world spatial index.
`Query2D::movement` selects bilateral filtering. A zero displacement in
`cast_all` returns overlaps. `GroundAgent` uses the actual prop shapes and
a conservative enclosing circle for terrain and map bounds. The XZ plane
ignores height. Use 3D sensing for bridges, stacked rooms and ceilings.

### Platform movement

Paint a collision layer in the [Studio tile editor](../examples/game-editor/README.md#build-a-platform-level).
`Terrain::paint_platform` uses the existing stroke, rectangle and flood
brushes. Auto follows water and rock as solid and treats other surfaces as
empty. Explicit changes are independent of terrain elevation and art. A
vertical run of ladder cells becomes one climbable region with a one-way
landing at its top. A `MovingPlatform2D` uses the top edge of its transform
and needs a stable placement ID. Move it with a patrol or an Update system.

For a Rust host, install `ActivityPlugin`, create `PlatformStage::new(&map)`,
call `initialize(&mut app.world)`, then add the stage as a plugin. The
motor uses the same native solver as the [TileCharacter2D control](controls.md).
It consumes centimetres internally and publishes world metres. A point
order is tried against the solver before execution. The search samples at
most 64 stops, tries up to 240 ticks per leg and spends at most 16,384
prediction steps per request. These limits can reject a valid route.
Planning treats lifts at their sampled locations. A missed landing emits
`platform-blocked`. Manual movement cancels the route. Completed legs and
remaining inputs survive save, restore and compatible live edits.

Use [platform.xr](../examples/game-editor/samples/platform.xr) for the
jump, landing and ladder event signatures. Script controls include
`platform-axis(x, z)`, `platform-jump()`, `platform-release()` and
`platform-drop()`. The axis persists until reset. Read `platform-velocity()`,
`platform-grounded()`, `platform-climbing()`, `platform-wall-sliding()`,
`platform-wall-side()`, `platform-floor()` and `platform-air-left()`.
Use `platform-arrived`, `platform-blocked`, `platform-dropped` and
`platform-respawned` for the other transitions.

### Recording and playback

Use `InputRecorder::new(&actions, rate)` for a fixed-rate Rust host.
Call `push(&actions)` once after each Input stage. `snapshot()` returns
an owned `InputRecording` that can be encoded with `encode()` and loaded
with `InputRecording::decode`. It uses XRack's `GameReplay` service to
compress consecutive equal frames. Stick components are stored as the
integer bit patterns of the original floating point values.

Start playback with `recording.playback(&actions, rate)`. Before each
step, call `queue(&mut actions)` exactly once. The input stage consumes the
queued frame, including both edges of a short tap. A second queue request
before consumption fails without advancing the cursor. The playback binding
matches the destination's action names at load, allowing a different key
layout and row order. Missing actions or a different step rate fail before
playback. Keep the destination action order fixed during playback.

The [Studio replay workflow](../examples/game-editor/README.md#record-a-local-play-session)
adds the scene name, per-actor tracks, accepted orders and per-step checks
to the same data. Use the local replay for gameplay regression and
[preflight](game-readiness.md) for complete save checks.

Use `ActionReplay::input(actor)` to inspect a channel. Its
`InputRecording::frame_at(tick)` returns the completed input frame, indexed
from one, in the order of `names()`. It builds a run index on first access
without moving the playback cursor. `ActionReplay::change_ticks()` merges
the first affected steps of input changes and gameplay orders across actors.
During playback, `Session::branch_recording()` continues recording from
the last verified step. The branch keeps the played prefix and drops the
unused suffix. Branching after a remap uses the destination action order.

### Per-bus signal processing

The Rust host can apply `content::mix::BusEffects` to any bus with `Mixer::configure_effects`. A sidechain detector reads a pre-effect bus, so routing has no order-dependent feedback. Set a threshold and ratio above one for stereo compression and choose attack and release in milliseconds. A zero cutoff bypasses filtering. `Mixer::meter` returns the latest block's channel peaks, RMS levels and greatest gain reduction. Pausing clears metering without advancing playback. Rewind also clears delay and filter history.

~~~rust
use xrack_game::content::mix::{Mixer, BusEffects};
let mut mix = Mixer::new(48_000, 2, 32)?;
mix.configure_effects(0, BusEffects {
    detector: Some(1),
    threshold: 0.12,
    ratio: 5.0,
    attack_ms: 12.0,
    release_ms: 320.0,
    low_pass_hz: 12_000.0,
})?;
~~~

### Animated tile maps and sprites

[TileSet](../crates/xrack-game/src/atlas/mod.rs) resolves a terrain snapshot
into a row-major frame plan. The palette is grass, soil, rock, road, water
and bridge. A rule's four bits are north (1), east (2), south (4) and
west (8). Only matching materials set a bit. A road with both horizontal
neighbors and no vertical neighbors uses mask 10. Mask 0 is an isolated tile.
An unassigned mask uses that material's fallback. Changing a rule changes art
without changing the surface used by navigation.

~~~rust
use xrack_game::atlas::{Grid, Strip, TileSet};
use xrack_game::terrain::Surface;

let grid = Grid { columns: 4, rows: 2, ..Default::default() };
let mut set = TileSet::new("terrain.png.xrtex".into(), grid)?;
let road = &mut set.tiles[Surface::Road.palette_index()];
road.connections.insert(10, Strip { first: 6, frames: 2, ticks: 5 });
let mut plan = set.resolve(&terrain)?;
let initial = plan.frames();
~~~

Read the frame list at tick zero and call `TilePlan::sample` with the absolute
simulation tick, including after a seek or checkpoint restore. Use
`TilePlan::sample_changed` to receive a sorted patch of changed cell indices
and frame values. Cells sharing a strip use one clock calculation. Rebuild the
plan when the grid or its rules change. `AtlasPreset::encode` and
`AtlasPreset::decode` exchange a tileset or sprite preset with Studio. The [Studio guide](../examples/game-editor/README.md#set-up-an-atlas-and-animated-actors)
covers the same steps with the visual picker.

`Flipbook` stores the current strip, loop mode, elapsed ticks, anchor, layer
and mirror flag on the actor. With `ActivityPlugin` installed, a reduced
simulation step advances by the actor's elapsed ticks. A completed one-shot
stays on its last frame and sends one `SpriteFinished` event.
[Actor scripts](../examples/game-editor/samples/flipbook.xr) can call the
reflected methods and subscribe to the corresponding signal.

A [TileLayer](../crates/xrack-game/src/atlas/layer.rs) keeps an independent
image, grid, opacity and a shared `TileStageLayer` record. `from_stage` imports
the existing stage representation and `stage()` exposes it for the native
stage encoder. The editor writes the complete layer settings into the scene.
The stage layer text stores IDs, planes, frames and orientations. Preserve
the image and editor settings separately when exchanging just this text.
The three-way scene merge handles disjoint painted cells independently and
treats a tile and its orientation as one conflict.

For point commands, `WorldMap::ground_route(start, goal, radius)` accepts
positions and radius in scene units. It checks the straight segment first
and otherwise searches the terrain grid. The return value excludes the
current point and ends at the requested destination. A blocked target
returns `None`. Test narrow paths with the intended radius. The passability
overlay represents the base surfaces alone.

### Preserving sprite phase across animation variants

A runner changing equipment mid-stride can use
`Flipbook::switch_preserving_frame("ArmoredRun")` to keep the logical
frame and its fractional progress even if the replacement uses different
cell numbers or durations. A missing frame or clip leaves the player
unchanged. A successful change clears the old clip queue and preserves
the play/pause state.

`frame_progress()` follows the authored frame direction, decreasing on
reverse playback. `set_frame_and_progress(index, fraction)` seeks without
replaying earlier markers. Fractions must be finite and within 0 to 1.
Positions use hundredths of a tick. At a frame boundary the cursor stops
at the last representable position inside the requested frame. Ping-pong
preserves its return leg for interior frames.

These Rust methods complement the existing actor callbacks. See
[Godot AnimatedSprite2D](https://docs.godotengine.org/en/stable/classes/class_animatedsprite2d.html)
for the corresponding frame and progress controls.

### Frame timing and markers

Each named `SpriteClip` supports up to 64 sparse `FrameKey` entries. A
key uses a zero-based logical index. Its optional cell can remap a frame to
any cell in the sheet. Zero ticks inherit the strip duration. A marker
fires on entering the frame, including the first running tick after a
restart. The [hit window example](../examples/game-editor/samples/markers.xr)
uses `Strike` and `Recover` to control an area and receives actual contact
events on subsequent simulation steps. Leave at least one simulation step
between the two markers for a visible hit window.

| Callback or signal | Behavior |
| --- | --- |
| `set-clip-speed(percent: int)`, `clip-speed()` | Signed rate from −1600 to 1600. Zero holds, 100 runs at authored speed. Set a negative rate before restarting to play backwards. |
| `seek-clip-frame(index: int)`, `clip-frame()` | Seek silently or read the logical index. `sprite-frame()` returns the actual sheet cell. |
| `clip-duration()`, `clip-complete()` | Duration in ticks at 100%, including the return span in ping-pong mode, and the completion flag for a one-shot. |
| `animation-marker(name: string, count: int)` | Multiple visits to a key in one step are coalesced and ordered by the first visit. The native `SpriteMarker` also includes the clip and logical index. |

#### Queue a sprite sequence

Use `play-clip` to interrupt, then `queue-clip` to append up to eight named clips. This [sample](../examples/game-editor/samples/action-chain.xr) plays a cast, a recovery and a looping idle. Attach `InputActions`, `CharacterMotor`, `Appearance`, `Attributes` and a `Flipbook` with those three names.

```xr
root.play-clip("Cast", true);
root.queue-clip("Recover");
root.queue-clip("Idle");
```

Every clip with a successor must be a one-shot. Trying to append after a loop fails immediately. `queued-clip-count()` excludes the current clip. `clear-clip-queue()` leaves it running. Reissuing the same clip without restart keeps its queue. An actual switch or explicit restart clears it. Renaming a clip also updates references in the queue. Clear a queued reference before deleting its clip.

The fixed step carries unused source time into each successor, including during reverse and fractional playback. A completion reports the name and last cell of the clip that ended, even if the next clip is already active. Saving preserves the queue. Exporting an atlas preset strips it.

The preview and player advance the same integer clock. The fractional
remainder, completion latch and pending first marker survive a checkpoint.
An exported atlas preset retains speed and frame keys and resets progress.

### Stereo playback and spatial sources

Use `Mixer::enqueue_stereo` for an interleaved `StereoTrack` at the mixer's
sample rate. A positional `Voice` carries mono samples, a world position,
a radius and an obstruction value. Both routes use the same bus processors,
sample clock and stereo output. A spatial move on a stereo track fails
without changing playback. The [Studio mixer](../crates/xrack-game-editor/README.md#audio-mixer)
can compare those routes using the same WAV. A preset stores bus configuration.
The host chooses when to start or stop voices.

For [2D and 3D scene sources](../crates/xrack-game/src/audio/source.rs),
load a `Simulation` with its `Assets`. If starting sessions directly, call
`GameProfile::bind_sounds` before `start` or `restore`. A sound key such as
`bell.wav.xrsound` follows the same manifest, streaming and cook path as an
image. The [actor fixture](../examples/game-editor/samples/sound.xr) shows
`play-sound()`, `pause-sound(paused)`, `stop-sound()`, `sound-frame()` and the
`sound-finished()` signal. Starting rewinds the clip. Stopping and pausing
never report natural completion.

Keep absolute sample positions in 64-bit integers. In Rust,
`SoundSource::cursor`, `SoundClip::frames()` and the frame count passed to
`SoundSource::advance` use `u64`. Use `u64::from` to widen per-tick counts
and `sound_frame_count` to size a long export without summing rounded
tick lengths. A `SceneVoice` can read a resident `SoundClip` or a
`SceneSound` that supplies just the requested window. The [long media
guide](game-media-release.md) covers disk usage, streaming and RF64 output.

The session advances its 48 kHz cursors before actor callbacks. Restoring a
checkpoint restores the playback position and resets the output queue,
delay taps and filter histories. Select `AudioMode::Capture` to read
`Session::audio_frames()` after each tick. `AudioMode::Silent` is the default
for headless use and preserves the same finish events. `AudioMode::Device`
mixes at most 64 audible voices and queues up to 100 ms for the native device.

An actor calling `play-sound()` from an animation marker starts a source
at that step boundary. The trace shows the source playing at sample zero.
The next mixed block contains its first audio samples. At the Studio rate
of 50 Hz, one block contains 960 stereo frames. Use
[`StereoWaveWriter`](../crates/xrack-game/src/audio/wave.rs) with the
expected frame count to stream a PCM WAV directly to a writer. Each call
to `append` accepts a slice of stereo pairs. `finish` checks that every
frame was written. See [synchronized capture](game-readiness.md#export-a-replay-with-synchronized-audio)
to collect the same samples alongside images and collider events.
Muted and out-of-range voices retain their clocks. The output shares the
device with other XRack effects. `Session::audio_stats()` reports queue depth,
dropped frames and underruns when a stream is open.

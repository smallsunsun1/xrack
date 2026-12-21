# Game development in XRack

See the [scene authoring panel](../examples/game-editor/README.md) and [world content, GPU passes and production limits](engine-production.md) for the native large-world workflow.

Choose the smallest working game for the behavior you want to build.

| Development task | Runnable starting point | API or workflow |
| --- | --- | --- |
| Build a new grid game with 2D and 3D views | [Switchyard](../templates/switchyard/README.md) | [VS Code project creation](editor.md#start-a-2d3d-game-project), stage grid, markers, checkpoints |
| Author tile levels and program puzzle logic | [Marker Workshop](../examples/beacon-relay/marker-workshop.xr) | [Stage editing](editor.md), `.xrstage`, Tiled stage import, live preview |
| Build a Rust game without an application DSL | [Phase Lock](../examples/rust-native/src/lib.rs) | [Native Rust views](cargo.md), state selections, timing and picking |
| Run a world with independent entities | [Ironwood](../examples/ironwood/README.md) | [ECS](ecs.md), continuous movement, map authoring, fixed ticks, AI and replay |
| Validate the player outside a window | [Ironwood simulation](../examples/ironwood/headless.rs) | Headless tests, map validation, command recordings, deterministic seeds |

For large authored worlds, see [streaming and simulation](open-world.md) for stable object keys, rate limits, checkpoint recovery, peer projections and the headless workload.

## Game and editor packages

Use [xrack-game](../crates/xrack-game/src/lib.rs) for native modules,
systems and scene data. [xrack-game-editor](../crates/xrack-game-editor/README.md)
hosts authored simulations, the remote protocol and the optional desktop
authoring interface. The [hybrid project](../examples/game-editor/README.md#mixing-native-systems-scripts-and-studio)
demonstrates how to keep local overrides across native code changes,
link an XRack script and build a consistent snapshot.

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

## Runtime services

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

Use [the graph API](../crates/xrack-game/src/graph/mod.rs) to validate node identities, endpoints and ordering. `Graph::from_rules` and `Graph::from_animator` convert the built-in presets. The two graph components take precedence over their presets. Behavior plans evaluate subtrees in reverse topological order without recursive traversal. Animation machines may loop. When using a motion graph, sample its clip names and blending through `Player::sample_graph`. The editor offers a [node canvas](../examples/game-editor/README.md#connected-behavior-and-animation-graphs).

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

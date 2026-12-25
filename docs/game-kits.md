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

### Change one instance

Run the commands below after binding both Wardens.

```sh
"$studio" balance --project "$work/pair.xrgame" --component Attributes > "$work/health.json"
```

In the row for level `arena`, actor 4 and field `health`, change only `value` from `"96"` to `"120"`. Keep the original field and any inherited value for the stale edit check.

```sh
"$studio" balance --project "$work/pair.xrgame" --apply "$work/health.json" \
  --export "$work/tuned.xrgame"
"$studio" debug-actor --project "$work/tuned.xrgame" --scene 1 --actor 4 \
  --ticks 3 --watch Attributes.health --output "$work/warden.jsonl"
```

The first tick receives 120 HP. Actor 5 retains 96 HP. Inspector edits and balance changes pin individual component fields. The scene stores each override alongside its inherited value. A later kit upgrade updates the inherited value and retains the local one. To remove a pin, export a fresh sheet, set `"inherit": true` on the row with `inherited`, leave `value` unchanged and apply it. Live damage and cooldowns never create overrides.

### Preview, upgrade and remove

Keep `kits.lock.json` with editable projects. Both a project copy and a balance export carry it forward. The streamed runtime bundle and cooked content do not require this authoring file. Rebuild the kit with a greater revision into `$work/guards-next` before running the next two commands.

```sh
"$studio" preview-kit --project "$work/tuned.xrgame" --kit "$work/guards-next"
"$studio" install-kit --upgrade --project "$work/tuned.xrgame" --kit "$work/guards-next" \
  --output "$work/upgraded.xrgame"
```

The preview runs the actual relink and project checks in a temporary directory. Its JSON report lists dependent packages, placements and changed components. Stale direct edits to package-owned data, an incompatible field or an unresolved dependency stop publication. A package with no placements can be upgraded too.

```sh
"$studio" unbind-kit --project "$work/tuned.xrgame" --name emberwatch \
  --level arena --placement 4 --output "$work/single.xrgame"
"$studio" uninstall-kit --project "$work/single.xrgame" --name emberwatch \
  --output "$work/clean.xrgame"
```

Unbinding restores the placement's pre-install components and drops its local kit overrides. The actor can be bound again. Uninstalling restores every remaining placement and removes the kit's contributions to the catalog, globals and shop. Remove dependent kits first. Each operation requires a fresh output directory and leaves its source intact.

## Resource definitions and namespaces

Define resources once in [kit.json](../examples/emberwatch/kit.json). The `bindings` object maps actor names to enemy keys. For example, binding Warden to warden adds a resource reference, Attributes, Skill, CastTiming, SkillSet, AbilityControl, Brain, Perception and Faction. A loot resource can create a LootTable. Items in live inventory require stable numeric IDs. A shop and a drop can share an ID when their stack size, equipment slot and bonuses agree. Conflicting definitions are rejected before installation. New sessions evaluate resource-backed components against the active catalog. Restoring a checkpoint retains the saved state.

Each package owns `kit::key` in the installed project. Within a package, a local name wins. An unqualified external name must match exactly one direct dependency. Use an explicit name when two packages export the same key. A dependent manifest can contain the following declaration alongside its actor names and revision.

```json
{
  "requires": {"emberwatch": 5},
  "resources": {
    "sentry": {"kind": "enemy", "health": 40, "abilities": ["emberwatch::cleave", "emberwatch::bash"]}
  }
}
```

A build checks local types, names and source. Each resolved enemy binding also runs the ECS projection checks for health, timing, damage and loot IDs, even before a placement exists. References into declared dependencies resolve at installation using minimum revisions. Missing dependencies, cycles, ambiguous references, wrong schemas and conflicting defaults reject the transaction. The package loader only reads data and XRack code. Native plugins are registered by the host.

A self-contained Window imports its local catalog with `import { GameData, EnemyResource } from "kit.json";`. The compiler checks references, creates typed declarations before lowering to MLIR, and tracks the JSON input. `GameData.warden.health` and `GameData.warden.ability.damage` work in AOT and interpreter builds. Name the file in Bazel `sources`. A standalone Window requires a closed catalog. Dependency resolution across installed packages belongs to Studio. See [Emberwatch](../examples/emberwatch/game.xr).

Durations are written with units such as `"550ms"` or `"1.5s"`. The minimum resolution is one millisecond. At 30 Hz the first duration becomes 17 ticks, at 50 Hz it becomes 28. Both paths round up once. The runtime owns mutable health, inventory and cooldowns. The common rules consume elapsed steps before accepting new actions. An accepted hit updates health before damage notification, and a lethal hit sends defeat after damage. A paused simulation consumes no steps.

## Give an enemy skills and a territory

Cleave declares Bash as its follow-up, so both keys are present in the dependent sentry. All combo links are checked again after namespace resolution.

The Warden in [Emberwatch](../examples/emberwatch/kit.json) can be placed in a Studio project without writing a new controller. Its actor script responds to combat signals. The ECS handles target selection, movement and skill timing. Use the two placements from the installation example to inspect the first 125 steps.

```sh
"$studio" debug-actor --project "$work/pair.xrgame" --scene 1 --actor 4 \
  --ticks 360 --watch Skill.cooldown --output "$work/guard.jsonl"
```

Look for `target-changed`, `ability-cast` and `ability-hit` records. The JSONL includes world positions and the current XZ positions of projectiles owned by the inspected actor. In the Field Kit arena both Wardens belong to team 1. The first guard has room to use Bash at range before closing in to use Cleave. The following definitions show a smaller example.

```json
{
  "name": "watch",
  "revision": 1,
  "actors": ["Guard"],
  "bindings": {"Guard": "warden"},
  "resources": {
    "shield": {"kind":"effect","operation":"shield","recipient":"caster","power":6,"duration":"800ms"},
    "slash": {"kind":"ability","damage":19,"range":2,"cooldown":"550ms","windup":"220ms"},
    "bash": {"kind":"ability","damage":6,"range":5,"cost":4,"cooldown":"2s","recovery":"180ms","effects":["shield"],
      "delivery":{"projectile_speed":12,"radius":2,"knockback_cm":45,"tick_damage":4,"interval":"200ms","duration":"600ms"}},
    "watch": {"kind":"behavior","team":1,"sight":18,"leash":28,"speed":4,"navigate":true},
    "warden": {"kind":"enemy","health":96,"abilities":["slash","bash"],"behavior":"watch"}
  }
}
```

Supply a `Guard.xr` actor alongside this manifest. Use `ability` for one skill or `abilities` for one to eight distinct keys in priority order. The first entry remains available through `GameData.warden.ability` and the ECS `Skill` component. `GameData.warden.abilities` includes all slots starting at zero. Each skill starts its own cooldown only after release. All slots share mana and the actor's windup and recovery lock. The AI checks the highest priority usable skill first. Moving out of range during windup cancels the attack without consuming mana or cooldown. The default recovery is 240 ms.

Bound combat skills require a positive base damage. They can apply up to eight named effects in order. Each effect supplies an `operation` of `damage`, `heal`, `shield` or `empower` and a `recipient` of `caster` or `target`. Damage requires a target. Shield and empower require a positive duration. The defaults are empower and caster. A missing effect list is empty. A single `effect` can be used instead of `effects`. Both lists and the optional `behavior` participate in cross-kit reference checks.

Perception uses distance in the XZ plane. Actors without a Faction are on team zero. A guard locks onto the closest living combatant on a different team inside its sight radius. The smaller placement ID wins ties. The guard keeps that target until it dies, changes allegiance or leaves the home leash. The leash must cover the sight radius. The guard returns home before reacquiring when pulled away. Guards use direct steering by default. Set `navigate` to true for walkable terrain, moving obstacles and crowd steering. Studio builds the navigation mesh from the scene. A custom Rust host can insert `PursuitMesh::new(SquadNavigation::bake(size, passable)?)` into the ECS and call `pursuit::refresh` before the first manual command. A guard without a valid route waits and retries. Attack range alone cannot reach through a blocked cell. Omit `behavior` for manual controls.

### Connect a melee attack to an animation

[The Warden kit](../examples/emberwatch/kit.json) includes a complete baked attack. The short example below uses a three-key track. Put this `attack` object inside the first ability of a two-slot enemy that also owns `bash`.

```json
{
  "kind": "ability",
  "damage": 12,
  "range": 2,
  "cooldown": "550ms",
  "windup": "120ms",
  "attack": {
    "clip": "Cut",
    "socket": "BladeGrip",
    "fps": 50,
    "hit_frame": 4,
    "hit_end": 6,
    "radius_cm": 8,
    "stagger": "140ms",
    "combo": {"open": 4, "close": 8, "next": "bash"},
    "samples": [
      {"frame": 0, "grip": [-30, 110, 0], "tip": [-90, 120, -130]},
      {"frame": 4, "grip": [0, 100, -40], "tip": [0, 100, -185], "root": [0, -12]},
      {"frame": 9, "grip": [40, 105, -20], "tip": [110, 100, -110], "root": [0, -18]}
    ]
  }
}
```

The frame numbers belong to the clip. At 50 fps, frame 4 is 80 ms into the clip. With a 120 ms windup, the actor holds the opening pose for the first 40 ms. A zero windup starts the clip immediately. A nonzero windup shorter than the first contact frame is rejected. A melee track and a projectile cannot occupy the same slot.

Supply 2 to 64 increasing keys beginning at frame zero. Grip and tip are root-relative positions in centimetres, with Y up and negative Z forward. The two root values are cumulative local X and Z offsets in centimetres. The first offset must be zero. The simulation captures facing on entry, applies only the difference between successive root samples, then checks the blade against the locked target after physics. With a `CharacterMotor` the controller owns displacement. With a navigation mesh, movement is also clipped to walkable ground.

Use `Strike::bake_socket` to sample a glTF animation. The blade extends along the negative Z axis of the selected node. Passing a motion root subtracts horizontal root travel from the grip and tip. When playing the original mesh the presenter compensates for the extracted motion so it is applied once. Serialize `strike.definition()` into the ability. A missing socket, clip or motion root leaves the previous track intact. [The GLB regression](../examples/emberwatch/playthrough.rs) checks the grip against the animated node at every sampled key.

```rust
let mut strike = xrack_game::melee::Strike {
    clip: "Finish".into(),
    socket: "BladeGrip".into(),
    fps: 50,
    hit_frame: 3,
    hit_end: 6,
    radius_cm: 15,
    ..Default::default()
};
strike.bake_socket(&mesh, Some("Pelvis"), 130)?;
let attack = serde_json::to_value(strike.definition())?;
```

The default hurt sphere has a 42 cm radius and is centered a metre above the target's origin. Attach `HurtSphere` to adjust those values. The collision test sweeps the blade between sampled positions over the inclusive hit window, including intermediate keys crossed during a long step. Each swing can hit the locked opponent once. A miss spends no mana or cooldown. Additional targets require a configured area effect.

An accepted contact opens the configured combo window. Queue the named follow-up with `cast-slot` against the same target. The queue accepts a single input and rechecks range, mana and cooldown at the end of the clip. The follow-up can cancel ordinary recovery. A damaging hit with `stagger` interrupts the victim's current action and discards queued input. A fully shielded hit does not stagger. The default stagger is zero. Untracked skills keep their existing fixed-step windup and recovery.

Use `session.cast_slot` or `AbilityControl::request` for animated commands. The low-level combat functions are immediate resolution primitives. The active socket can be queried through `xrack_game::melee::socket(world, actor, "BladeGrip")`. In a Studio trace, inspect `weapon.frame`, `weapon.grip`, `weapon.tip`, `weapon.hit` and `weapon.queued`. The save includes the prior sweep position, hit flag, animation phase, queue and stagger deadline.

### Projectile and area timing

A skill without `delivery` still hits immediately. A positive `projectile_speed` in world units per second launches a homing projectile in the XZ plane. Each projectile can travel twice the skill range. A missing or defeated target or an exhausted travel budget expires the projectile. The caster can have 32 projectiles in flight. A full queue rejects the cast before spending mana.

1. Windup uses the existing cast pose and interruption checks. On release, the actor pays once, starts recovery and cooldown, receives caster effects and emits `ability-cast`.
2. At contact the intended target takes the primary hit. Other living opponents inside `radius` receive the base area hit in placement order. The caster and allies are excluded from splash damage. Only the intended target receives the additional target effects.
3. Surviving victims move away from the source by `knockback_cm` centimetres, limited by the navigation mesh where available. A positive `tick_damage` also requires an `interval` and `duration`. Periodic damage uses current armor and shield. Refreshing the same caster and slot restarts its timer. Separate sources can coexist.
4. At 50 Hz the example burns at steps 10, 20 and 30 after impact. A checkpoint stores the remaining distances, elapsed intervals and targets. Pausing consumes no simulation steps.

The 3D player and Studio display flights with spare particle emitters. Authored effects take priority. Optional `launch_sound`, `launch_particles`, `hit_sound` and `hit_particles` carry game-defined IDs through `FeedbackEvent`. Map those IDs to the host's assets. Zero leaves a channel silent. Use a `CueTrack` for cues tied to animation frames.

### Script and Rust controls

Declare only the ports for components present on the actor. Casting requires `AbilityControl`. The weapon signals require `AttackSet`. Import [EntityRef](../examples/game-editor/samples/EntityRef.xr) or declare the same record. Only declare `target-changed` when the actor has Perception.

```xr
callback cast-slot(slot: int, target: EntityRef);
signal ability-cast(slot: int);
signal ability-hit(slot: int);
signal projectile-expired(slot: int);
// AttackSet
signal weapon-pose(grip: vector3d, tip: vector3d);
signal weapon-hit(slot: int, frame: int);
signal weapon-missed(slot: int);
signal combo-queued(slot: int);
// Attributes
signal staggered(ticks: int);
signal target-changed(previous: int, target: int);
```

`cast-slot` queues one intent for a fixed step. The actor receives `ability-cast` once on release and `ability-hit` on each direct or area impact. Expiration emits `projectile-expired`. A periodic damage tick never replays the original cast. Target changes carry placement IDs, with zero for no target. In Rust, call `session.cast_slot(actor, slot, target)?` to issue a replayable command, or use `SkillSet::slot` with the installed resource key to look up the index. Use `xrack_game::abilities::remaining` to read the cooldown in steps. Checkpoints retain the selected slot during windup, per-slot timers, target and home position. When changing priorities in a kit, explicitly overridden skill fields follow the resource key. Removing an overridden skill rejects the upgrade until its overrides are cleared.

Replay inputs can specify a slot and two placement IDs. Here the fourth placement uses Bash against the second. As with live commands, the target must already be in range when issuing the order. For a test in the example arena, move placement 4 to the open corridor at [520, 322] and use a balance sheet to increase `SkillSet` field `additional[0].skill.range` to 20 on placement 4.

```json
[{"steps":12,"events":[{"type":"cast_slot","actor":4,"slot":1,"target":2}]}]
```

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

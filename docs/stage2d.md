# Assemble and replay a 2D stage

Open [the bridge rehearsal](../examples/tidelight/content/bridge.xrstage)
in XRack Atelier. The two actors share
[a skill](../examples/tidelight/content/flare.xrskill). They use different
joint attachments, launch ticks and colors. A third instance starts
[the bridge collapse](../examples/tidelight/content/fall.xrskill).

## Run the example

Use absolute source and output paths with Bazel. These commands export an
independent set of files and record the same scene at 60 ticks per second.

~~~sh
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$PWD/examples/tidelight/content/bridge.xrstage" --tick 62
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$PWD/examples/tidelight/content/bridge.xrstage" --export "$PWD/demo/shot.xrstage" --cache "$PWD/demo/shot.xrtake" --check
bazel run //examples/tidelight:tidelight -- --stage "$PWD/demo/shot.xrstage" --take "$PWD/demo/shot.xrtake" --ticks 62 --snapshot "$PWD/demo/frame.png"
~~~

An installed Tidelight player can open `--stage` directly. Use
`--stage path/to/shot.xrstage` to try an export without rebuilding the
game. Use `--tier desktop`, `--tier mobile-compute` or
`--tier mobile-cpu` to exercise the corresponding limits on the current
device. Running a profile locally does not verify a phone or its driver.

## Edit the scene

1. Choose **Stage**. Drag a PNG background, an `.xrworld` map or an
   `.xrwater` shallow-water recipe onto the viewport. **Add asset** also
   opens a file picker. A stage has one map, one background and one water
   surface. The water workspace handles the separate tank solvers.
2. Drop an `.xratlas` on the view. Choose a sequence and outfit for an
   animated actor, or a single sprite key for a prop. Positions are world
   pixels. The positive Y direction points down. Drag a visible actor to
   move its whole waypoint path. **Copy rig inputs** transfers the fixed-step
   control keys from the rig preview to the selected stage actor. A skill
   animation cue can override the sampled movement. Edit scale, rotation, layer, order, tint,
   receiver and shadow masks in the inspector.
3. Select an actor and add a skill or effect graph. The inspector supports
   a joint name or authored socket, a local offset and an independent
   world target. Local simulation follows the current attachment. Choose
   world simulation to leave emitted particles behind. A world-space graph
   uses the stage scale in pixels per meter and its original Y-up axis.
4. Duplicate an actor to copy its skill instances, or duplicate a single
   instance and reassign its owner. Instance parameters override the shared
   preset and live values for the same key. Select a skill and click empty
   space in the viewport to set a target.
5. Click a cue to inspect its first visible frame. Drag horizontally to
   retime it. An edit to a shared timeline applies to every instance of that
   skill. Edit the instance start to retime a single copy. Adding a cue to a
   bare graph creates a separate skill file. **Undo** and **Redo** restore
   the scene and the skill draft together.
6. Use the tools list to create a flame, breaking wave, water entry,
   breakable prop or reflective surface. Select a static sprite before
   choosing **Break sprite**. Templates create ordinary external documents
   on save. Particle simulation and the water profile are independent
   of the display refresh rate.
7. **Inspect** shows the affected instances for each input asset and
   the current field readings. Filter by asset path or instance name.
   The open stage monitors its inputs, including while paused.
   **Reimport** relinks dependencies and checks the desktop, mobile compute
   and mobile CPU budgets. A rejected edit keeps the last playable state.
8. **Export stage** writes the stage plus its dependency set. Prefer an
   empty destination for a new package. Conflicting files are reported.
   Studio also follows these references when it cooks a selected stage.

## Bind game data

The strip under the timeline cycles through the selected event fields and
typed graph parameters. Cycle the source, then choose **Bind**. The
picker only offers compatible types. **Default** clears a live parameter
binding or restores a typed event value. Adjust the shared binding map for
a particular layer, spline index, normalized arc distance or fallback.

| Destination | Sources |
| --- | --- |
| Point | Socket, target or a point on a spline |
| Direction | Socket velocity, contact normal or spline tangent |
| Integer | Terrain property `xr_surface_id` or the tile ID |
| Scalar | Local time in seconds, water depth or surface height in meters |
| All typed fields | A checked literal value or explicit fallback |

A binding contains a `source` and an optional typed `fallback`. One example
is `{"source":"WaterDepth","fallback":{"Scalar":0.5}}`. A missing source
without a fallback reports the affected field. Bindings are sampled before
the event for that fixed step. The impact cues of both pilots send
`weapon`, `faceNormal` and `surfaceId` to the same spark emitter.

## Runtime and external files

| File | Ownership |
| --- | --- |
| `.xrstage` | Camera, duration, actors, instances, targets, terrain and water references |
| `.xrskill` | Shared graph, type policy, bindings, defaults and ordered action markers |
| `.xrfxtype` | Cell size, idle ticks, priority and platform-specific listener, slot and lamp budgets |
| `.xrvfx` and `.xrvfxlib` | Effect graph and imported modules |
| `.xratlas` and PNG | Character, accessories, terrain and companion material pages |
| `.xra` | Native mesh pages cooked at export and loaded by the standalone player |
| `.xrworld`, `.xrchunk`, `.xrlight` | Map catalog, independently loaded regions and stored indirect light |
| `.xrwater` | Fluid parameters, initial state and recorded inputs |
| `.xrtake` | Frozen contacts, water samples, fragments, cues and typed particle inputs |

Paths inside a document are relative to that document. Keep project file
names portable. Parent traversal and absolute references are rejected.
The standalone player loads the external mesh pages through its byte
reader. The editor uses the source mesh provider while authoring.
[Production](../crates/xrack/src/effects/stage2d/mod.rs) mounts assets and
registers a single stage. [Plan](../crates/xrack-game/src/stage2d/plan.rs)
checks references and graph types. [Playback](../crates/xrack-game/src/stage2d/playback.rs)
owns the fixed clock and contact order. Applications keep gameplay
authority in their game logic.

The inspector can switch a live stage to a recorded take.
`--cache shot.xrtake` saves it. `--replay shot.xrtake` opens it in Atelier.
A take stores the simulated water and rigid-body results. Particle
rendering still follows the chosen device profile. The player reconstructs
the original event inputs, so changing a contact, controller or obstacle
requires live mode and a fresh recording. Seeking suppresses audio.
Forward playback delivers each recorded sound on its tick. Each sample
keeps the ordered solid contacts and first water entries with their stable
fragment ID, skill instance, position and impulse. The monitor separates
these totals from authored water pulses. Solid contacts count solved
contact points exceeding 0.02 N·s. A resting shard can contribute on
consecutive steps. A floating piece continues to exchange forces with
the water without producing repeated entry events. Recordings
are checked against the resolved stage, skill, type, atlas, water and
graph metadata. Images and audio remain separate files.

## Light, sorting and interaction

`Output::Light` draws an additive halo. The independent
`Layer.illumination` envelope lights scene receivers. Use `Emitter` to
hold a lamp at the source, `Contact` for a flash at a game event and
`Ballistic` for an event light that follows its launch velocity and gravity.
Lamp range, gain, color, offset, lifetime, softness, mask, shadow flag and
per-emitter count are editable. A 3D host can supply `Player::scene_lights`
to the normal scene light model. Atelier includes a wall and floor for
checking the light independently of its halo. This uses deterministic
emitter or game-event anchors and does not require full GPU readback.

Attach a player once to `Artwork.effects`. The canvas slot of each
emitter selects a plane, order and optional `Inside` or `Outside` clip.
A matching art draw writes the clip. Equal-order artwork is submitted
first. A water surface can reflect only layers submitted before it.
The integrated stage advances each player once, including when several
layers and views display its output.

In Tiled, assign a shared `.xrm2d` to the tile property `xr_material`.
The importer bakes the auxiliary pages into the atlas layout. The optional
`xr_platform` property accepts a JSON object such as
`{"one_way":true,"travel":[64,-16],"period_ms":2000,"conveyor":24}`.
The tile inspector can edit these values and normalized collision
outlines. Choose **Draw collider** and start on an occupied tile.
Click each vertex and choose **Apply collider** to update that tile
throughout the map. Importing a material in the tile inspector applies
its settings and companion maps to all frames of the selected tile.
Direction arrows identify one-way surfaces. View changes use
the Tiled parallax origin. Repeated image layers use their own packed
frame. Unsupported blend modes and group blending approximations produce
import warnings. Blend operations are applied in draw order.

See [the art and effects guide](game-art-effects.md) for regional
listeners, inspection, continuous collision queries and GPU validation.

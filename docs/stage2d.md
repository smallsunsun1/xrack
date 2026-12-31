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

Use [Production tools](atelier-production.md) for selection-wide edits,
dependency lookups, joint comparisons, spatial probes and per-emitter
diagnostics. **Ctrl+Shift+P** opens the panel with playback paused.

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

## Work with shared skills

Opening a skill searches the scene manifests alongside it. Pass `--root`
to include owning stages in ancestor folders of the skill within that
project. When multiple instances refer to the file, pick the scene and
instance in the preview list. The interactive picker remembers an explicit
selection in the editor preferences. **Skill references** reopens the list.
If a remembered instance no longer exists, select again.

`--check` lists candidate scene and instance names under `content.owners`.
If `needs_context` is true the command is reporting options only. No
owning stage has been selected. Select one explicitly for build scripts.

~~~sh
xrack-atelier --source flare.xrskill --set "stage-context=bridge.xrstage#Dawn flare" --check
xrack-atelier --source flare.xrskill --set "stage-context=bridge.xrstage#Jade flare" --replay bridge.xrtake --tick 94 --check
xrack-atelier --source bridge.xrstage --set "stage-item=Dawn flare" --set stage-private=true --save-as shots/fork.xrstage --check
~~~

The `stage-context`, `stage-item` and `stage-filter` selections are read-only
and can accompany `--replay`. Other inspector edits require live playback.
Use `--set stage-filter=Dawn` to open the inspection panel and search the
current frame's markers, contacts, bindings and asset users. Search by
actor, clip, marker, field or asset name. An empty filter shows all rows.

Edits to a shared skill intentionally apply to every reference. Choose
**Make unique** *before* editing to fork a single instance. Its new skill
file stays alongside the original so relative references remain valid.
Referenced graphs, modules and art are still shared. Changing the stage
file name alone keeps the linked paths. Export to a new directory for an
independent dependency set.

The editor records the stage and skill versions separately from undo.
Opening or reloading checks the source bytes against the linked stage
and skills before accepting their versions. Saving checks the versions
again under writer locks, prepares assets and publishes the stage last.
The verified revisions are captured before unlocking. If verification
fails, the editor restores the changed files. A conflict or a deleted input leaves the draft open.
Resolve the external change or save to a fresh directory.

## Author events and animation

A direct graph instance stores `event` on the cast. The suggested entry
follows the declared channel list. The connection order does not select
the trigger. Click the channel button to cycle through the graph's external
events, or type the exact name in **Event name**. **Add** writes a typed
event marker with that name. Changing the selection does not retarget
existing markers. Removing an entry used by a cast reports the instance
and missing name.

**Play motion** adds an animation marker. Choose a clip and an optional
root joint for a branch mask. `priority` determines which action can
interrupt a playing clip. Durations below are milliseconds.

~~~json
{"tick":10,"action":{"Animate":{"clip":"Strike","end":"Return","fade_in_ms":40,"fade_out_ms":90,"priority":5}}}
~~~

| End mode | Playback |
| --- | --- |
| Auto | Follow the clip's looping flag. Non-looping actions return to the controller. |
| Return | Play once, then return even for a looped clip. |
| Hold | Keep the final pose until release or interruption. |
| Loop | Repeat until release or interruption. |

**Release pose** adds `{"Resume":{"fade_ms":100}}` to the timeline.
The underlying controller keeps advancing with its input history throughout
the action. The host reads two ordered lists after each forward advance.

- `Production.motion_events` contains starts, interruptions, blend-outs
  and completions.
- `Production.motion_cues` carries rig notifications such as footsteps,
  hits, sounds and effect markers. Each entry names the actor, rig part,
  optional cast, visible tick and authored clip cue. The host decides
  how to handle a notification. A sound marker alone does not play a
  second copy of a sound scheduled by the skill.

A full-body clip takes ownership of its markers. A masked action only
replaces markers for its joint branch, so an arm attack can retain the
running controller's footsteps. A clip held on its last pose stops
emitting. An explicit loop repeats even a normally non-looping clip.
Frame-zero cues arrive on the first advance. Both lists are recorded.
Seeking and redrawing restore the sample without re-firing callbacks.
Pause on a marker to see its name on the stage. In **Inspect**, the
current frame lists each actor, clip, cue kind and clip-local time.

### Chain actions on independent slots

A skill marker can start a `Montage` on an actor. The section clock and
fade windows use stage ticks at 60 Hz. Trim offsets use milliseconds.
In the following example, the `weapon` slot starts with `Strike` and
branches into `Surge` if the actor's recorded `chain` parameter is above
0.5 at the end of the wind-up.

~~~json
{
  "tick": 0,
  "action": {
    "Montage": {
      "slot": "weapon", "priority": 2, "entry": "wind",
      "sections": {
        "wind": {
          "clip": "Strike", "root": "swordArm",
          "ticks": 18, "lock_ticks": 10, "fade_out": 4,
          "branches": [{"gate": {"Above": ["chain", 0.5]}, "to": "surge"}]
        },
        "surge": {
          "clip": "Surge", "ticks": 20, "speed": 1.5, "looping": true,
          "fade_in": 4, "fade_out": 3
        }
      }
    }
  }
}
~~~

`Actor.controller.changes` supplies parameter snapshots on the stage
clock. Each section tests its branches in order at the boundary. The first
match wins. Otherwise follow `next`, or leave the slot. Positive section
durations allow cycles without infinite transitions in one step. A section
can set `trim_ms`, playback `speed`, `looping`, a joint `root` and the mix
`mode`. All named clips, masks and branch destinations must resolve.

Slots are evaluated by name after the actor's regular clip or controller
and the single `Animate` action. A lower priority cannot replace a playing
section. The lock window also blocks an equal priority. A higher priority
interrupts immediately. `{"StopSlot":{"slot":"weapon","fade_ticks":5}}`
explicitly releases one slot.

An outgoing section can continue to affect the pose during a fade. Only
the active section owns new markers. Additive gestures retain underlying
notifications. A full override can suppress them, and a masked override
only suppresses the joints under its root. On a section boundary the new
pose is available immediately. Its first interval owns the frame-zero
cues. `motion_events` and `motion_cues` carry optional `slot` and `section`
names. The authored skill and committed sections are checked when loading
a take. Rebuild takes after changing a controller, clip or skill.

## Bind game data

The strip under the timeline cycles through the selected event fields and
typed graph parameters. Cycle the source, then choose **Bind**. The
picker only offers compatible types. **Default** clears a live parameter
binding or restores a typed event value. Adjust the shared binding map for
a particular layer, spline index, normalized arc distance or fallback.

| Destination | Sources |
| --- | --- |
| Point | Socket, target, a spline point, nearest actor or crowd center |
| Direction | Socket velocity, contact normal, spline tangent, nearest actor direction or velocity |
| Integer | Terrain property `xr_surface_id`, tile ID or nearby actor count |
| Scalar | Local time, water depth, surface height, distance in pixels or proximity falloff |
| Color | Tint of the nearest actor |
| Flag | Whether the probe matched any actor |
| All typed fields | A checked literal value or explicit fallback |

A binding contains a `source` and an optional typed `fallback`. One example
is `{"source":"WaterDepth","fallback":{"Scalar":0.5}}`. A missing source
without a fallback reports the affected field. Bindings are sampled before
the event for that fixed step. The impact cues of both pilots send
`weapon`, `faceNormal` and `surfaceId` to the same spark emitter.

Use **Collision layer** on a cast to bind a particular support layer.
With automatic selection, the material binding can identify the layer.
Otherwise XRack queries visible solid supports and picks the closest
surface, breaking ties by layer ID. An empty decoration cannot displace a
surface. `Normal`, `SurfaceId`, `ContactPoint` and `RelativeVelocity` use the
same contact. Platform travel uses the global simulation clock. Velocity
is relative to the moving support, including conveyor motion. Point and
direction payloads are transformed into the emitter's simulation space.
An unused-field warning identifies inherited data with no compiled reader.

Checking a selected scene, cooking it for Studio or exporting it validates
the target graph profiles and executes the entire shared fixed-step
timeline in memory. No audio or gameplay callback is dispatched. This
detects missing inputs on late cues before publishing. The error includes
the visible frame, simulation step and binding context.

For a proximity input, specify a measurement and its circle. This example
selects a direction for a typed parameter or a field such as `faceNormal`.

~~~json
{
  "source": {
    "Nearby": {
      "query": { "radius": 340, "include_owner": false, "from_target": false },
      "output": "Direction"
    }
  },
  "fallback": { "Direction": [0, -1, 0] }
}
~~~

Probes sample the pivots of visible stage actors at the beginning of the
step, before motion advances. An optional integer `plane` limits the query.
Velocity uses the preceding stage pose, including the actor's world-space
movement track. Live point and direction parameters follow the same local
origin, axis flip and velocity units as event payloads. Literal parameter
values and parameter defaults stay in graph space. The recording keeps the
raw reading, owning cast and geometric evidence for comparison with the
converted value. Re-record takes after changing the data layout.

## Stream a large map

The world index includes every chunk for export. A live player reads only
the union of the primary window, additional views, actor activity and
upcoming spatial interactions. Keep the byte reader available for the
life of the production. The following scene properties describe a camera
cut and a second view. Local positions and view sizes use world pixels.

~~~json
{
  "camera_path": [
    {"tick": 29, "at": [400,154]},
    {"tick": 30, "at": [9600,154]}
  ],
  "streaming": {
    "lookahead": 8, "padding": 64, "follow_actors": true,
    "views": [{"name":"Scout","center":[5400,154],"size":[640,308]}]
  }
}
~~~

Inspect `residents` and `light_pages` in the stage summary. Returning to a
chunk reapplies the recorded destruction set. Fracture cues keep a
collision area active for the shards' lifetime. The area uses the
transformed sprite, launch velocity, gravity and remaining stage time.
Multiple overlapping areas share tile boundaries. Cutting away from
a standing pier leaves the floor in place under falling debris. A
destroyed tile still removes its support. Shard launch vectors, rig
angles and shallow-water impulses use widened intermediate arithmetic.
The axial moment of inertia is integrated from the visible triangles in
the shard's local frame. This avoids a target-specific 3D eigensolve for
the only free rotation of a planar shard. Camera movement fetches
overlapping light pages. Breaking a non-casting tile leaves the bake
intact. Removing a caster resamples nearby occlusion and affected shadow paths
at the original light page resolution. The patch includes a six-cell halo
for indirect transport and blends at the edges. Only map receivers
participate. Live direct lighting uses the updated silhouette.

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

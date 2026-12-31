# Build a 2D game with authored effects

[Tidelight](../examples/tidelight/README.md) is a three-crossing action game
for desktop and WebGPU. It uses a shaded character rig, attachable gear,
a chase camera, typed impact messages, destructible platforms, an animated
ocean and a boss encounter. Run `bazel run //examples/tidelight:tidelight`.
Choose **Watch a run** and take over with a movement or combat input.
Press F to inspect live events or pin the most recent effect frames.

Use the [stage and skill workflow](stage2d.md) to assemble actors, maps,
gameplay cues, effects and water in one timeline. The editable
[bridge scene](../examples/tidelight/content/bridge.xrstage) runs in
Atelier and in Tidelight with the same external files.
Follow the [stage notification rules](stage2d.md#author-events-and-animation)
when connecting footsteps or attack markers to gameplay. The stage clock
delivers the same markers when advancing through a recorded take.

[Atelier production tools](atelier-production.md) add batch preview and
undo, saved resource sets, controller breakpoints, subgraph editing, live
proximity inputs and stage-wide effect diagnostics. Launch the panel with
**Ctrl+Shift+P** or add `--set work=monitor` to an Atelier preview.

[Breakwater](../examples/beacon-relay/reef/) is a short playable example.
The same authored sprite, terrain and effect files drive the native window,
headless playthrough and GPU captures.

~~~sh
bazel run //examples/beacon-relay/reef:breakwater
bazel run //examples/beacon-relay/reef:breakwater -- --locale zh-CN --indirect --ribbon
bazel run //examples/beacon-relay/reef:breakwater -- --check
bazel test //examples/beacon-relay/reef:breakwater_test
~~~

Click or touch a destination to swim. Selecting a crate plans a route and
triggers a surge when close. WASD or the arrow keys take direct control.
Space surges, E swaps the accessory and R restarts. Collect the six crystals
and enter the gold gate at the east end. The **Bounce light** switch changes
the lighting without changing movement or collision. The game test also
checks the keyboard and pointer sequence in the interpreter and Rust AOT.

## Build and ship

For a Bazel player use `//crates/xrack:xrack_player`. It exposes
`xrack::game` and `xrack::effects` without the Studio frame transport, plugin
loader or authoring application. When a host also imports the underlying
game crate directly, select `//crates/xrack-game:xrack_game_runtime`.
For Cargo use the `game` feature on `xrack`. Use the Studio-enabled targets
for hosts which actually communicate with a running editor.

The [Bazel package](../examples/beacon-relay/reef/BUILD.bazel) separates
UI code and catalogs, game code, and external game content. Declare the
artifacts under `data` and resolve them at runtime. A packaged installation
reads `reef-content` next to its executable. Developer runs use Bazel
runfiles. Changing the artwork leaves the executable usable.

To assemble an installable package on x86-64 Windows, use a fresh destination.

~~~sh
bazel build //examples/beacon-relay/reef:windows_release
python tools/release/game_bundle.py install bazel-bin/examples/beacon-relay/reef/windows_release.xrpkg installed-reef --target windows-x86_64
python tools/release/game_bundle.py verify installed-reef
installed-reef/Breakwater.exe --check
~~~

Use `bazel info bazel-bin` to find the output directory when convenience
links are disabled. Rebuild the release to ship content changes. The
installer checks its receipt against the installed files. See
[release groups and patches](game-media-release.md#build-a-release-in-bazel).

### Recreate the source fixtures

[Atelier](editor.md#edit-2d-art-and-effects-in-xrack-atelier) can export
fresh copies of the example packs into an empty folder. Use absolute
paths when running inside Bazel.

~~~sh
xrack-atelier --sample skin --save-as sources/koi.xrsprite --export reef-content/koi.xratlas
xrack-atelier --sample map --bake-light --export reef-content/island.xrworld
xrack-atelier --source examples/beacon-relay/reef/content/current.xrvfx --check
~~~

Keep [current.xrvfx](../examples/beacon-relay/reef/content/current.xrvfx)
alongside these exports. It describes three input channels. The game sends
`wake` for movement, `break` for an impact and `pearl` for a pickup.
To test an input without running the game, select its emitter in Atelier.
Use the arrows to choose an external event. Enter **Event position (XYZ)**
in the graph's coordinate space, velocity, normal, strength and any typed
fields. Click **Trigger** to send the event on the current tick. A canvas
click places the event at the pointer and remembers its position for the
next trigger. Save a simulation recording to retain the inputs separately
from the production graph.
A graph's typed attributes appear as unused when neither the receiving
emitter nor a downstream inheriting emitter reads them. The
[stage guide](stage2d.md) covers named channels, contact sampling,
recorded actions, sharing and independent skill copies.

Keep the `Pearl` and `Ribbon` looks and the `Swim` motion when replacing
the example art. The sample swimmer changes the influence of its default
motion with speed. Its four joint tracks come from the atlas.

| Runtime input | Files that travel with it | Loading entry point |
| --- | --- | --- |
| Actor or flipbook `.xratlas` | Referenced PNG pages | `Artwork::library` or `Flipbook::load` |
| Terrain `.xrworld` | Region files, atlas index, PNG pages and any `.xrlight` page | `WorldIndex::decode`, `mount` and `WorldMap::stream` |
| Particle system `.xrvfx` | Imported `.xrvfxlib` modules, textures and meshes | `EffectGraph::link`, `Assets` and `Player::new` |
| Water scene `.xrwater` | Initial water, obstacles, material and timed impulses in one document | `liquid::Recipe::decode`, `start` and `Playback::seek` |
| Simulation cache `.xrsim` | Matching graph, `.xrspec` and referenced `.xrstate` pages | `Archive::open`, `Snapshot` and `Player::resume` |

The Breakwater map has 14 direct lights and a 100 by 39 irradiance grid.
The packaged game loads 11 external files. It stops using the original bake
after the first pickup or broken crate. Restart restores the initial map.
If a published page, region or lighting file changes, publish its new
content-addressed filename and update the manifest.

The editable `.xrsprite` recipe and its original layered source belong
in the art workspace. Save the source when reimport is needed. A game
that uses the cooked atlas only needs the index and page files. The
`.xrvfx.layout` sidecar records graph positions, annotations and groups.
Moving or annotating cards preserves simulation identity. Keep an editable
`.xrm2d` material with the referenced layer project. Its companion images
are packed into ordinary atlas pages during export.

## Animate, light and break artwork

1. [Resolve external assets](../examples/beacon-relay/reef/assets.rs)
   into one `Artwork` instance. Mount each library once. Keep its
   `Mounted` handle for subsequent frames.
2. Register a shared `art::Stage` for the scene. Keep the returned binding
   alive while [ArtLayer2D](controls.md#effectclock-effectlayer2d-and-artlayer2d)
   or a world view can draw it. Match the logical camera size to input
   conversion. The 2D transform uses radians. The public projection control
   accepts degrees.
3. Clear transient draws, place visible map cells and pose each actor.
   Give actors non-overlapping ID ranges of at least `Mounted::part_count()`
   entries. The actor's base and the library's layer slots preserve IDs
   across animation frames and outfit changes.
4. Supply local joint deltas, morph weights and a named outfit through
   `Appearance`. `Mounted::play` applies the rig and attaches the selected
   accessories at animated sockets. For separate attachments use
   `Mounted::dress`. `Artwork::pick` tests the deformed triangles, page
   alpha, sorting groups and masks.
5. Set ambient light, point, spot, sun, projected or polygonal lamps and
   occlusion edges. Set `Artwork::indirect` for a live irradiance grid.
   Use `Artwork::bake` for a fixed pose and clear `baked` to resume dynamic
   updates. The bake takes precedence while present.
6. Apply edits with `WorldMap::transaction` and send damage to
   `WorldMap::damage`. Rebuild the affected collision and shadow edges.
   Split the returned `Shatter` and attach `Debris` to the physics world.
   [Garden](../examples/beacon-relay/reef/garden.rs) demonstrates UV
   remapping into a packed page, contact collection and lifetime cleanup.

### Mix authored rig clips

A rig stores a `MotionBank` of named clips. Each joint key holds a
translation, rotation in radians and scale in bind space. Morph keys
store signed weights. `Mounted::play` samples the active clip at the same
millisecond cursor as the sprite frame. Configure `Appearance.motion`
to select a different clip, override its local time or blend its weight.
Manual joint transforms are composed after animation. Explicit morph
weights override their keyed values.

A `MotionLayer` can cross-fade all tracks, replace just the authored
tracks or add a delta to the current pose. Set a root joint to affect
one branch and leave global morphs alone. Disable playback to edit the
bind pose. The [headless rig tests](../crates/xrack-game/src/art2d/tests.rs)
exercise short-arc rotation, loop seams and multiple layers.

### Animate the solved rig and synchronize cues

Use [`Animator::advance`](../crates/xrack-game/src/art2d/controller.rs) to
evaluate a state graph. Its parameters control blend points, gated
transitions and fades. Each clip's cue interval excludes its previous
sample and includes the new one. Pass `None` to `RigClip::events` only
when the first sample should include time zero. Dispatch the resulting
sound, effect, hit, foot and signal cues once on the game clock.

Compute the animated locals first. Supply measured world contacts to
`Plant::track` with the support and actor transforms. On moving platforms
this keeps the anchor in the platform's coordinates. Clear it when the
foot lifts. Use a named target for a two-bone limb, FABRIK or CCD chain.
Run `ChainSpring::constrained_pose` with bumpers and the same time step.
Hand the solved pose to the mounted art. Use this pose for sockets and
shadows as well as visible skinning. Reset spring state on a discontinuity.

### Hierarchy, parallel motion and retargeting

A `MotionGraph` can name a group as its entry or a transition endpoint.
`StateGroup.children` lists direct children. Its entry must be one of
them. A node can have one parent. Up to 16 nested groups are supported.
An ancestor transition applies to descendants. Its minimum time and
`After` gate keep the elapsed time spent in sibling states. `Finished`
uses the current leaf's clip. For simultaneous candidates the higher
priority wins, then the nearer source and finally authored order.

Use up to 16 named `MotionRegion` entries for independently advancing
controllers. Each region has its own state hierarchy, transition clock,
blend state, optional root mask, mode and weight parameter. Regions
share the input snapshot and run in name order before single-clip
overlays. They cannot themselves contain regions or overlays. At zero
weight a region keeps time silently. Use `Animator::advance_rig` and
`MotionReplay::sample_rig` when a rig is available. They suppress notifications
anchored outside the source layer's branch. Global cues remain available.
Bank-only sampling reports raw track markers. `FiredCue.track` distinguishes
the base clip, overlays and named regions. `MotionReplay` restores pose and
clock on rewind and reports committed transitions on forward steps.

`Retarget::prepare` resolves a source rig onto a destination. It matches
exact joint names plus explicit aliases, allows extra helper bones between
matched ancestors, transforms translations through bind-space axes and
length ratios, and remaps cue joints, morph tracks and masks. The profile
can mirror motion, select and prefix clips or include the controller and
solvers. It rejects duplicate destinations and incompatible chains.
`Skin::transfer_motion` commits only after the complete candidate validates.

### Build a sprite material

The color texture uses sRGB. Normal vectors and packed occlusion,
roughness, metalness and height use linear channels. Provide separate
opacity and emissive images when needed. `Atlas::pack_surfaces` follows the
color sprite's trim, rotation, logical size and padding across the matching
pages. Relief offsets are measured in source texels. Use
`Material.smooth` to integrate a downsampled footprint. Leave it off for
crisp texel sampling. Receiver and caster masks are independent.

The posed normal basis follows the deformed triangle, including reflected
transforms. Alpha-weighted silhouette edges can block lamps as a joint
moves. The same basis is used for baking and the live view. Multiply,
Screen, Overlay, Darken, Lighten, Subtract, Difference and Linear Dodge
compose in draw order with clipping. Water reads the backdrop captured
before its layer. A later object cannot appear in that reflection.

The material inspector also controls smooth sampling, water blending,
dissolve and its luminous rim. A layer can override sampling with
`Appearance.smooth`. An atlas supplies matching auxiliary pages for the
body, accessories, terrain, tile objects and spline decoration.
`ShadowSource::Mesh` casts the boundary of the posed triangles.
`Alpha` extracts the visible silhouette after the texture, cutout mask,
dissolve and sprite clip. `Outline` uses painted polygons in normalized
source coordinates. Their even-odd fill supports holes. The rasterized
modes sample at most 1024 cells on either axis. Mesh casting stays exact.

### Stream the world and its lighting

Use `WorldIndex.lights.apply` to restore the authored ambient color and
lights, supplying the first mounted page and the number of atlas pages.
Keep the boundary edges in the lighting state. Append moving lights after
the rig is applied. Load the optional irradiance page with
`WorldIndex::load_light_map` and assign it to `Artwork.baked` for
static terrain. The loader checks the source identity against the rig,
atlas, layers, strips and region inventory. Drop the page after runtime
destruction. A static page contributes indirect radiance and occlusion
inside its recorded bounds.

A map can contain negative coordinates. Use `WorldIndex::window` to compute
the resident regions for a camera. Keep its mounted chunk cache alive between
windows so unloaded edits remain available. The example keeps all four
regions resident. A `Boundary` can supply sweeps, wall shapes, shadow edges
or a distance field for particle collisions.

For a streamed host, create one [`Pager`](../crates/xrack-game/src/art2d/pager.rs)
per world. Call `plan` or `prefetch` with the new window. Fetch the returned
tickets and supply their bytes to `accept`. A ticket carries its generation
so a superseded request cannot pull an old region back into view. Call
`commit` after delivery. The last complete map stays available while
another window is loading. Use `RegionIo` for native asynchronous reads.
A browser can deliver the tickets from its own asynchronous asset store.
Persist `Pager::changes` before discarding the pager.

`Landmark` retains object geometry, layer projection, rotation, visibility
and custom properties. Use `objects_at` for picking and `waypoint` on paths.
`AutoTile` uses the same neighborhood rules as the game atlas. Spline
decoration follows distance along the curve, including across chunk seams.

To stream lighting, publish each bounded bake with `WorldIndex::page`.
`visible_light` reads just the overlapping sections. A later section wins
in an overlap. A full bake can supply uncovered cells. After a world edit,
refresh chunk identities and call `retain_current_pages` so only sections
whose source still matches can be reused. Set both `Artwork.baked` and
`Artwork.indirect` to mix static and live indirect light. A `live_weight`
of 0 selects the bake, 1 selects the live field. Direct light still follows
the current lamps.

For a moving platform sample `WorldMap::landing` using the old and
desired foot positions, the two step times in milliseconds and the
allowed grade. Use `WorldMap::carry` for a continuing contact and
`WorldMap::damage_at` for timed destruction. `WorldIndex::contacts`
returns solids, one-way edges and light blockers in the same view.
Derive `navigation` and `particles` from this frame after changing tiles.
One-way faces are evaluated by the foot sweep. Closed solids form the
distance field and the rigid-body walls.

### Break a spatial mesh

For spatial destruction, capture a posed, closed convex mesh with
`fracture::Solid::capture`. Generate sites or call `break_at` and attach
the pieces with `BodySet::attach`. The cutter seals the exposed surfaces
and recenters the render geometry and collider at each volume centroid.
Use `BodySet::collect` for impulses and `BodySet::scene` for rendering.
For concave or disconnected input use `Assembly::capture`. It can recover
exact cells for suitable closed surfaces or use bounded approximate convex
decomposition. Inspect `approximate`, `original_volume` and `volume` before
accepting the result. An open or invalid surface is rejected.

`Collection::weld` derives bond area from overlapping cut faces. Assign
partition IDs to separate larger load-bearing groups from inner joints.
`Breakable::remove_support` redistributes weight. `strike` consumes fracture
work before dividing the remaining kinetic budget among newly released
bodies. Advance the rigid world once, then `collect` broken joints and
contacts. The [bridge example](../crates/xrack-game-editor/app/atelier/rupture.rs)
converts rupture and floor contacts to particle inputs on that same clock.

### Move water and read back forces

Choose a solver based on what must move.

| Need | Solver | Output |
| --- | --- | --- |
| Splash and overturning waves in a plane | FLIP/PIC with one cell in depth | `Liquid::canvas` or `sheet` |
| A free surface with overhangs and a moving obstacle | Volumetric FLIP/PIC | `Liquid::mesh` or `section` |
| A coastline or long reach with wetting and drying | Shallow-water `Basin` | `bed_mesh`, `mesh` and `WaterCell::velocity` |

All distances use metres and velocities use metres per second. The planar
solver uses unit thickness. Fill particles, sample the current obstacle
poses, call `step` and apply the returned reaction to each participating
body once. The world adapter can perform this exchange directly. Fluid
substeps handle pressure and contacts without stepping the host world.
Reconstruct a mesh only when it is needed for drawing. On a coast, use
`pulse` for a localized source and `floating_ball` to exchange momentum
with debris. A single surface height per cell cannot represent an overturning
crest. Both implementations are CPU simulations with bounded domains.

A [water recipe](../crates/xrack-game/src/liquid/recipe.rs) records initial
conditions and impulses on a 60 Hz clock. `start` constructs a fresh
playback. Seek backward to rebuild from the initial state. A rejected
impulse leaves the previous frame available for retry. Rebuild after
changing the source or solver.

## Run an effect in a game

`xrack::game::vfx` owns the effect format, compiler, fixed-step reference
simulation and ECS integration. The renderer lives in `xrack::effects`.
Use one player and one playhead for all views of a system.

* Compile with the intended budget. Use `Compiled::instance` for headless
  logic, or register a `Player` and use its name with `EffectLayer2D` and
  `SceneView3D.render-extensions`. Use the viewport revision to invalidate
  both views after a committed step or scrub.
* Queue parameter changes, external events, force fields and injections
  before advancing the target tick. Configure `follow_scene` for live
  collision surfaces or supply a scene and fields with `environment`.
  Child emitters consume the previous tick's signals. This limits a cycle
  in the route graph to one generation per simulation step.
* Use `Event::message` and `Event::payload` for structured channels.
  Channel fields map to named attributes. Integer and flag values are
  checked before they enter the simulation. The compiled graph also
  validates node sockets, subgraph references and write targets.
* Register `EffectPlugin` in a `GameApp`. Give each host or GPU system a
  distinct `Source`. Bind a GPU player to the `Bus` with `bind_bus`, call
  `exchange` to deliver pending inputs and publish completed captures, and
  consume `EffectOutput` on the host. Treat GPU messages as asynchronous.
  Resolve authoritative hits on the fixed-step gameplay clock.
* Allocate enough feedback entries for the number of ticks between polls.
  Inspect `dropped_captures` when the consumer falls behind. Full particle
  and trail inspection is opt-in. For a smaller asynchronous readback,
  call `Player::sample_slot(Some(index))` on successive frames and compare
  its tick against the committed cursor. Pass `None` for statistics only.
  This leaves the game feedback queue untouched. `compact` discards old inputs for
  forward-only playback. Keep checkpoints and the input journal when an
  exact rewind is required.

### Reuse graphs and inspect a scene

Use `EffectGraph::link` to resolve imported modules through an explicit
asset reader. Alias-qualified groups, templates, tables, formulas and
presets can be shared by several effects. Conflicting parameter or channel
types and cyclic imports are rejected. See the [Tidelight graph](../examples/tidelight/content/currents.xrvfx)
and its [shared library](../examples/tidelight/content/ember.xrvfxlib).

Named passes run after a declared stage and can depend on earlier passes
at that stage. Each can iterate 1 to 16 times. `Graph.result` is the primary
output. `Graph.outputs` holds additional named pins. Use `Input::Socket`
for the primary value or `Input::Output { call, port }` for a named one.
Expansion preserves a single evaluation of the group per invocation.

A `Kernel` accepts up to 16 inputs and lowers to at most 192 numeric
instructions. Postfix formulas address inputs with `a` through `p`. For
example, `a b * 0.5 + sat` multiplies two values, adds one half and clamps
the result. `Kernel::from_wgsl` uses Naga to parse and validate one pure
function of up to 8192 bytes. Use `f32`, `vec2f`, `vec3f`, `vec4f`, immutable
local bindings, vector construction and swizzles, arithmetic, supported
math functions and `select`. Both execution paths consume the same lowered
operations. Shader entry points, global resources, arbitrary calls,
branches, loops and variable writes are rejected.

`Table::Data` stores a typed grid with up to 1,048,576 entries in x-fastest
order. `Index` uses a linear index. `Nearest` and `Linear` use normalized
XYZ coordinates clamped to the grid. The latter interpolates up to eight
neighbors. Flags and integers require discrete sampling. Implement
`DataInterface::read` to return a first offset and a contiguous range of
typed `Datum` values for the requested tick. Use `Instance::pull` or
`Player::pull` with a typed provider or trait object. `GpuSystem::pull`
records a copy in the active encoder. You can also submit a `DataWrite` directly. A fixed-clock input
recording stores `Drive::Data`. Snapshots preserve overridden values.
Changing a grid shape or element type requires a new definition.

`Pattern::ALL` provides procedural sources for both spaces. Use
`pattern.recipe(space)`, set the seed and call `variant(index)` for an
order-independent variation. `build` creates an editable graph.
`append_to` adds qualified nodes to an existing graph with the same
coordinate space. A module's `recipes` map is available through
`Library::recipes`. Mesh and texture files remain external.

Use [`Director`](../crates/xrack/src/effects/director.rs) for scene-wide
admission and inspection. Attach a unique player per source. A source can
still draw through several registrations. Declare a typed spatial stream,
subscribe matching receivers with bounds, then publish contact batches.
`Director::frame` dispatches them before player exchange. Advance the bus
for local clocks and returned game events. A receiver sees events from
earlier clock boundaries, including when producer and receiver frequencies
differ. Set player targets independently of draw order.

`capture(0)` reports the latest host update, its message counts, returned
events and per-source state. Clone the retained frame to keep it while
live playback advances. A GPU sample carries the **observed** tick, which
can lag both the requested and committed ticks. Use `watch` to select a
slot and `find` to filter sources by name. Clear history at a scene cut.

For automatic spatial listeners use `RegionPool::step` with the complete
observer list and unique contact sequence numbers for the current game
tick. Each signed cell gets a shared player. A full inbox spills into
additional listeners up to the configured limit. An invalid or oversized
batch is rejected before advancing a clock. Use `RegionPool::clear` on a
scene reset. The caller owns the source ID range. Attach each player
returned by the director once to `Artwork.effects`.

A captured `SceneFrame` exposes a bounded event trace, the number of
omitted entries and exact delivery totals. `matching` filters by source,
camera, asset, emitter and channel. `diagnose` distinguishes an absent
input, a missing resource reported by the host, a missing subscription,
a rejected event, culling, an allowance reduction and delayed simulation
or readback. Use `Director::views` to replace the camera set in one call.
Full inspection releases its own request on exit. Explicit game feedback
remains active until its owner releases it.

### Retained views with resident world batches

A viewport that mixes a `GpuWorld` batch and a scene can redraw when GPU
feedback arrives, even with an unchanged camera. The batch supplies color and
depth without reliable motion for every surface. A cached view with implicit
hybrid tracing uses a stable ray sample in that case. Ray queries still run.
Explicit ray tracing, progressive or temporal AA, path tracing and active
temporal GI keep their own sample sequences.

When worlds share lighting, the viewport combines their occupancy first.
It uses separate full-width injection and propagation buffers shared in
command order. The device accounts for the scratch allocation once and
retains the history and occupancy of each participant separately.

### Smoke and fire

Use a single depth slice for canvas flow and a volume for world smoke.
Sources inject velocity, density, fuel and heat. Couple particles by
emitter name. Set the pressure iteration count, buoyancy, cooling,
confinement and turbulence within the selected profile. The rendered
volume samples the scene depth and accounts for self-shadowing.

The `optics` settings use linear RGB. `flame` and `core` define a color
ramp above ignition, with `core_heat` setting its upper endpoint.
`flame_extinction` controls flame absorption separately from soot.
`detail` selects optical variation between zero and one. The detail
field follows the simulation time, wind and buoyancy. The low profile
disables the extra optical variation and shadow rays.

`Medium.transport` selects Euler, midpoint backtracing or MacCormack
advection. The latter reverse-traces the predicted field and clamps each
correction to its source neighborhood. Use 1–8 substeps, nonnegative
viscosity and scalar diffusivity, a combustion expansion coefficient and
edge loss. Substeps share the particle deposits for one game tick. The
pressure solve targets the divergence from fuel consumption. Edge loss
is an absorbing band inside a closed velocity boundary. Medium quality
limits substeps to two. Low quality uses one Euler step.

A medium can include eight `VolumeLight` point or spot sources.
`cone_degrees` is the half angle, with 180 for a point. An optional
parameter translates the light with xyz and scales intensity with w.
Each shadow ray integrates soot up to its light. Optical controls include
a backward phase lobe, approximate diffuse fill under self-shadowing,
temperature coloring sampled at three wavelengths, edge feathering and
stable ray-start jitter. The diffuse term is an approximation to multiple
scattering.

For device measurements, enable `Player::profile(true)` and read
`Player::device_profile` after submission. Time queries require
`TIMESTAMP_QUERY` and `TIMESTAMP_QUERY_INSIDE_ENCODERS`. Unavailable
intervals have no mean. The [Atelier monitor](atelier-production.md#trace-a-whole-system)
describes scope, history, readback and memory accounting.

### Choose a device budget

`Limits::desktop()` and `Limits::mobile(compute)` set initial pool sizes.
Use `device_limits` before creating a low-level `GpuSystem`. A `Player`
uses the available device limits when choosing compute or CPU simulation.
CPU simulation still requires storage buffers to draw live particles.
On devices without those buffers install a matching baked flipbook for
decorative effects. Interactive effects need a live representation.

A `Governor` distributes particle slots and fluid cells by priority,
visibility, coverage and distance. Feed measured costs through `observe`
and apply each choice at a tick boundary. Lower live allowances limit new
births. Existing particles can finish and publish their final signals.

Baked and hidden views can advance without a simulation pool. Returning to
live rendering rebuilds decorative state from at most one second of history,
capped at 120 ticks. Old bursts stay expired and this pre-roll sends no game
events. A system with pending inputs, feedback or a checkpoint remains
live. Scrub a live system in increments of at most 4,096 ticks, drawing
between advances, or resume a matching checkpoint.

The current graph supports eight custom four-component attributes, 29
user channels and up to 64 trail samples per particle. Particle pools,
trail storage and volume resolution also depend on the selected device.
The [GPU tests](../crates/xrack/effects_gpu_test.rs) exercise depth, masked
indirect lighting, simulation parity, readback, baked views and resumption.

## Regression checks

Use the repository root for these commands. The GPU target needs a graphics
adapter. The WebAssembly checks require the matching Rust standard library.

~~~sh
bazel test //crates/xrack-game:game_test //crates/xrack-game-editor:editor_test
bazel test //crates/xrack-game-editor:atelier_test //examples/beacon-relay/reef:breakwater_test
bazel test //examples/tidelight:tidelight_test //examples/tidelight:tidelight_gpu_test
bazel test //crates/xrack:effects_gpu_test //examples/beacon-relay:effects_probe_gpu_test
cargo check --locked -p xrack --target wasm32-unknown-unknown --no-default-features --features game
cargo check --locked -p xrack --target wasm32-unknown-unknown --no-default-features --features game,web-3d,web-shaders
~~~

| Change | What to check |
| --- | --- |
| Emitter or event code | Compare the [reference tests](../crates/xrack-game/src/vfx/tests.rs) with the [GPU tests](../crates/xrack/effects_gpu_test.rs). Confirm event order, overflow reporting and one committed tick for multiple views. |
| Rig or terrain code | Check [projection, rebind, painting and collision](../crates/xrack-game/src/art2d/tests.rs) and the [interactive undo and export cases](../crates/xrack-game-editor/app/atelier/tests.rs). |
| Content format or loader | Exercise [Tiled import and chunk streaming](../crates/xrack-game-editor/src/atelier/tiled/tests.rs), [layered art](../crates/xrack-resources/src/layered/tests.rs) and the [installed content tests](../crates/xrack-game-editor/src/atelier/tests.rs). |
| Renderer quality | Check a player with and without compute, a texture-only baked view, a million-tick decorative pause and an interactive effect which must remain live. |

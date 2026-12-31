# Production tools in XRack Atelier

Open a document in Atelier and choose **Production tools** in the lower
right, or press **Ctrl+Shift+P** on Windows. The panel pauses normal playback.
**Close** or Escape returns to the document. **Save report** writes a JSON
inspection or selection. Use the main editor's **Save** to publish document
edits. **Write files** and **Save to library** have their own disk operations.

~~~sh
art="$PWD/examples/tidelight/content"
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/bridge.xrstage" --root "$art" --tick 62 --set work=batch --edit
~~~

The [bridge](../examples/tidelight/content/bridge.xrstage) contains two
actors using the same skill, several static sprites and a collapse effect.
Open [currents.xrvfx](../examples/tidelight/content/currents.xrvfx) to work
on expressions or the emitter pool. The available tabs follow the current
document. The standalone app and Studio's `atelier` command use the same
window and command handlers.

## Review a batch before applying it

Click a checkbox to add or remove an item. Clicking its name changes focus.
The filter searches for every whitespace-separated term in the name, ID,
description and displayed value. **Select matches** includes other pages.
Clearing a filter preserves checks. **Invert matches** changes only the
filtered set. Changing categories clears incompatible selections.

| Document | Editable properties |
| --- | --- |
| Stage actors | Move, scale, rotation in degrees, plane, draw order and linear RGBA |
| Stage skill instances | Start offset, stagger, local offset, attachment space, criticality and tint |
| Layered sprites | Visibility, opacity, normalized pivot, material from the active layer and restore source visibility and opacity |
| Effect emitters | Rate, burst, capacity, priority, enabled state and delay offset |

Moving actors translates every waypoint. A cast offset uses the coordinates
of its attachment. Stagger adds the chosen interval times each selected
instance's ordinal in scene order, starting at zero. Sprite opacity applies
before parent and cel opacity. A normalized pivot is relative to the first
available exposure of each layer. Linked material references stay linked.

1. Choose a property, enter a value and click **Preview changes**.
2. Read each change. On stages, sprites and canvas effects, use **Show
   original** and **Show changes** to compare the current frame. The preview
   is separate from the document and its history.
3. Click **Apply batch**. A new value or selection invalidates the proposal.
   One undo restores the whole batch. Invalid numbers, out-of-range cues,
   mismatched material maps and failed effect compilation leave the original
   document intact.

For a pool adjustment on a copy of the bridge effects, select **Pulse** and
**Foam**, set **Capacity** to `272`, preview, apply and save. Reopen the stage
and compare the same interval with **FX monitor**. Higher capacity allows
more particles and consumes more memory. Check each target profile.

## Inspect and move an asset set

**Project assets** uses `--root`, the source directory, or a folder chosen
in the panel. It indexes saved files. Save a draft before copying it. The
desktop uses a background scanner. Changes to the file length or modification
time trigger reparsing. **Full rescan** also catches replacement files that
kept both. Hidden paths, links, junctions and common build directories are
skipped. Audio, images, chunk data and simulation state pages stay on disk.

The category button cycles through documents, all files, issues, resources
without direct owners, size, reference count and the current selection.
A resource without an indexed owner may still be loaded by gameplay code.
Never infer that deleting it is safe from this view alone.

- **Find owners** and **Trace inputs** follow the shortest path to each
  reachable entry. The number on a row is its distance in edges. Click a
  neighboring card or a linked detail to focus that resource.
- Mark files and use **Save report**. **Load selection** accepts the saved
  relative keys in another checkout of the same project.
- **Copy with inputs** creates a fresh `XRack-Assets-0001` directory (or the
  next available number) inside the destination. It preserves subdirectories,
  shared assets and effect layout sidecars. The receipt is
  `.xrack-selection.json`. A cancelled copy, a broken dependency or a
  detected file change aborts the operation. Prior copies remain untouched.

The index follows stages, skills, sprite recipes, material maps, atlas pages,
world chunks, baked light pages, simulation archives, effect libraries and
sprite or mesh outputs. Nested effect module paths are relative to the
importing graph. It can also follow Tiled maps, tilesets and external glTF
buffers and images. The copy covers indexed references. Runtime-computed
paths and arbitrary third-party formats need explicit selection. This is
a source handoff. Use the [release workflow](game-art-effects.md#build-and-ship)
to cook and validate a shipping package.


### Cross-project changes

Choose **Cross-project** with a set of source assets checked. Select an
existing destination project and give the imported tree a subfolder.
**Preview changes** follows shared dependencies and preserves layout
sidecars. **Same content** reuses an existing file with the same bytes at
the target path. If another file occupies that path, change the subfolder.
The two project roots must be independent.

**Reimport sprites** accepts saved `.xrsprite` documents, source artwork or
material inputs. It finds affected recipes, applies their saved overrides to
the current source and rebuilds sibling `.xratlas` indexes with external,
content-addressed PNG pages. Existing exports at other paths and old pages
are left alone. Review the file list before replacing a sibling index.

**Repair references** lists missing files. **Match unique names** fills
unambiguous matches among the checked rows, or all filtered rows when none
are checked. To disambiguate, pick a row, enter the replacement's path
relative to the project root and choose **Use replacement**. The draft
maps old paths to replacement paths. The writer edits known fields in XRack
documents, Tiled JSON and XML, and glTF JSON. A label containing the same
text stays intact. Sibling-only or hashed inputs may require restoring a
leaf at the old location. Hashes must match. Restore complex subtrees or
ambiguous shared library roots together.

For each operation, inspect **Preview changes**, then choose **Write files**.
The summary lists up to 256 files. **Save report** includes the full set.
The editor checks file versions, stages writes and rolls back a failed
publication. The last successful file transaction can be undone and redone
within the session. Undo stops if a written file changed or another document
started using a newly created asset. Reload any affected open documents.

## Diagnose layered motion

Select a rigged sprite layer or open a stage with animated actors. Choose
**Animation**, a joint, and a range such as `0..180`. **Capture range** samples
the loaded take or live controller, including the pose after constraints and
springs. The sprite view uses the current layer and its recorded input changes.

- The line follows joint angle. The viewport traces the joint in world
  coordinates. Gaps indicate missing exposures or a hidden actor.
- Change the breakpoint filter to state changes, markers or skill actions.
  **Run to next stop** performs a silent scrub. The clock stops on the exact
  tick even when a display pulse spans several simulation steps. The breakpoint
  list, previous and next buttons, one-step buttons and timeline also seek.
- Inspect state time, transition gate, priority, interruptions, action owner
  and marker. Every taken edge is recorded, including a chain returning to
  the original state inside one tick.
- A mask excludes an entire branch. An unkeyed joint can still be blended
  toward its rest pose by a cross-fade. The first weight is the layer input.
  The second is its surviving coefficient after subsequent blends.
  Additive layers can take the sum above one.
- **Pin pose** stores the selected frame. Seek elsewhere for a position
  delta and shortest signed angle delta. **Jump to reference** returns to it.

Stage and sprite clocks use 60 ticks per second. A standalone effect uses
its own frequency. Inspect up to 3,600 ticks per capture and move the interval
for longer scenes. Normal playback alone dispatches gameplay sounds.


### Edit a controller or transfer motion

In a sprite project, choose **Animation → State machines**. Check sibling
states, then select the entry row. **Group states** creates a parent.
**Parallel region** copies the selected states and their internal transitions
to a separate clock. Enter a mask joint to limit that region to one branch.
Review the draft and **Apply to document**. **Playback trace** includes the
full path, independent state times, weights and committed edges.

**Retarget** accepts another `.xrsprite` document. The default profile adds
clips with a `copy_` prefix. Use `joints` and `shapes` to map source names to
target names. Leave `clips` empty for the whole bank. Enable `controller` or
`solvers` to transfer those references as well. **Preview mapping** shows
the target names, translation scales, key and cue counts, and every clip
that would be replaced. Changes to the path, layer or draft invalidate the
preview. **Apply to document** keeps the mesh and bind pose.

In a stage, **Animation → Action slots** edits the selected skill. Enter
a slot and clip, then **Append clip**. Repeat at the same tick to chain
sections. **Release slot** inserts a stop at the playhead. A shared skill
changes for all its users. The [slot rules](stage2d.md#chain-actions-on-independent-slots)
cover branches, priorities and interruptions.

## Compose expressions

In **Node groups**, select an expression on the result row. **Select inputs**
finds its upstream expressions up to a particle write. Check or uncheck
individual nodes to refine the selection. Choose the result again if needed.
The diagram shows up to four neighbors on either side. Use the socket and
consumer rows for further connections.

Give the group a name and click **Create group**. A pure group accepts 16
named arguments and returns a primary result plus up to 15 named results.
With **Multi-output** enabled, selected leaves and values consumed outside
the selection receive names such as `out12`. The caller retains its wires.
If a selected call already feeds the parent through a named result,
the new group forwards that pin once to all of its consumers. Extraction
rejects attribute reads that would cross a write.

**Enter group** opens a definition. **Expose or rename pin** promotes an
input or updates an existing argument. **Edit result** creates or renames
a named result using the pin field. Clear the field to remove an existing
unused result. At the call site pick a named output or use **Pick output**
for the primary result, select a receiver input and **Connect here**.
**Expand this call** restores the local nodes and connections. Calls inline
once per invocation even if multiple outputs feed different receivers.

### Define a kernel or stream a field

Choose **WGSL function**, name a node and edit one pure numeric function.

~~~wgsl
fn rim(tint: vec4f, power: f32) -> vec4f {
    let glow = smoothstep(0.0, 1.0, power);
    return vec4f(tint.rgb * glow, tint.a);
}
~~~

The compiler checks the signature, expression budget and every caller.
**Save and insert** adds an instance to the current graph. Functions support
straight-line float and vector expressions. Branches, loops, resource access
and arbitrary shader entry points are outside this subset.

**Data interface** edits a typed grid. For example, a two-point color ramp
can be sampled by entering `0.5,0,0`.

~~~json
{
  "size": [2,1,1], "sampling": "Linear", "element": "Color",
  "values": [[0.04,0.55,0.94,1.0],[1.0,0.36,0.12,1.0]]
}
~~~

**Save definition** sets the source layout and defaults. **Publish at tick**
writes values with that layout to the input journal and advances one tick.
Scrubbing back before the write restores the prior values. Save an archive
to replay the changes independently of the external provider.

### Generate effects and preview a volume

Open **Presets** and choose a pattern. The preview has its own timeline.
**New variation** derives a new seeded recipe. Adjust a bar or press its
minus and plus buttons to preview a change at the same tick. The first
eight controls cover density, arms, speed, scale, twist, spread, trail
samples and peak color. Use **Edit settings** to
adjust the shape, HDR palette, scale, motion and trail samples, then
**Run preview**. **Add to graph** uses the name as a namespace and preserves
the receiving clock. Use the same space as the recipient. Each effect can
own one fluid. **Replace graph** swaps the graph and layout in one undo
step. Existing input journals must still resolve.

**Save to library** stores the recipe in a `.xrvfxlib` module. Open an
existing library before updating it. The editor preserves other module
exports and checks for changes on disk. Recipes from linked modules also
appear in the list. Saving a recipe captures its settings, while saving
the effect captures the resulting editable graph.

The volume panel exposes substeps, pressure iterations, turbulence,
confinement, extinction, emission exposure, detail and thermal blending.
Choose **Volumes** to compare the current medium with Smoke, Inferno or
Nebula. Cycle the advection method, add a jet or light, or edit the medium
directly. **Inspect CPU field** evaluates the draft through its displayed
tick from default inputs. It reports occupied cells, density, remaining fuel,
peak speed and heat, and the divergence error before and after projection.
**Apply volume** writes the medium to the graph.

## Bind proximity data

**Spatial inputs** lists typed parameters and event fields for every cast.
Choose a probe source, radius in pixels and an optional draw plane. The circle
shows the search region. The center uses the socket or the authored target.
The query skips hidden actors and excludes the owner by default. A hit on
the boundary counts. Equal distances are ordered by actor ID.

| Port | Measurements |
| --- | --- |
| Point | Nearest pivot or mean pivot of all matches |
| Direction | Unit direction or nearest actor velocity |
| Scalar | Distance in pixels or linear falloff from one to zero |
| Integer | Number of matches |
| Flag | Any match |
| Color | Tint of the nearest actor |

An empty radius returns zero count, false and zero falloff. Other quantities
use the typed fallback. A missing target when centering on the target also
requires a fallback. **This instance only** gives the cast a separate skill.
**Shared skill** applies to the shared source. Per-instance parameter
overrides have priority and must be cleared first. **Jump to event** seeks
to the committed sample. A step beginning at tick 72 appears at tick 73.
The live probe at 73 can therefore differ from the value recorded for that
event. The [binding rules](stage2d.md#bind-game-data) apply in the game too.

## Trace a whole system

Open **FX monitor** on a stage or standalone effect and capture a range.
The starting frame establishes live occupancy. Counts accumulate on every
simulation substep after it through the end frame. Slower emitters retain
their occupancy between steps without repeating event counts. The graph
shows total live particles at the displayed clock rate. Per-emitter peaks
include intermediate substeps.

Sort by warnings, peaks, messages or slots. **Show emitters** drills into
one cast. **Solo instance** filters drawing while other simulations continue.
**First warning** and **Go to peak** locate a problem. Distinguish rejected
spawns, lost messages, invalid particle data and typed input fallbacks. View
inbound channel counts and outbound signals in the detail list. These are
fixed-step CPU simulation counters.

**GPU & memory** samples the registered players on the actual device.
**Start live** advances the simulation. Pick an instance, enter a particle
slot and advance to obtain its readback. Pin memory to compare residency
after further steps. Simulation timestamps bracket a submitted update batch,
which can include several ticks. Draw intervals cover a single placement.
A second view can add draws without stepping the system. Timestamps arrive
asynchronously. A dash indicates missing data. Inspect pending and skipped
counts before comparing samples. The latest 128 intervals are retained per
player, with up to 32 pending readbacks. Counts, means and extrema cover
all completed intervals since profiling began or was reset. The JSON
`statistics` section keeps these aggregates after older intervals leave
the history.

Resident bytes cover owned buffers and logical image payloads. They exclude
driver overhead, transient uploads and external render targets. These figures
describe individual effects and cannot be used as whole-frame GPU time or
total device memory consumption.

## Reproduce a review without opening a window

~~~sh
art="$PWD/examples/tidelight/content"
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/bridge.xrstage" --tick 62 --set work=monitor --set work-value=0..210 --set work-do=capture --set work-report="$PWD/bridge-report.json" --check
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/currents.xrvfx" --set work=batch --set work-mark=Pulse --set work-mark=Foam --set work-field=capacity --set work-value=272 --set work-do=preview --check
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/bridge.xrstage" --root "$art" --set work=assets --set work-mark=bridge.xrstage --set work-report="$PWD/selection.json" --check
~~~

For a device report, add `--set work=monitor --set work-do=device
--set work-extra=0 --set work-measure=12 --check`. This renders a warm-up
frame and up to 12 forward frames through the offscreen renderer before
reading the timestamps. The offline command accepts 1 to 240 frames.

To inspect a generated effect, use `--set work=groups --set work-do=generate
--set work-pick=Bloom --set work-seek=56 --check`. Add
`--set work-do=replace-fx --save-as PATH.xrvfx` to persist the graph.
Use `work-do=fluid` and `work-do=audit-fluid` for a grid report.

Other panel keys are `motion`, `groups` and `space`. Use `work-pick` for an
exact key or title, `work-query` for filtering and `work-seek` for a tick.
`work-list` loads a saved selection and `work-copy` accepts a destination
directory. Arguments run in order. `--check` reports the final state, and
`--snapshot` renders that state. Regenerate existing takes and simulation
checkpoints after changing the graph, controller or recording layout.

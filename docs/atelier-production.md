# Production tools in XRack Atelier

Open a document in Atelier and choose **Production tools** in the lower
right, or press **Ctrl+Shift+P** on Windows. The panel pauses normal playback.
**Close** or Escape returns to the document. **Save report** writes a JSON
inspection or selection. Use the main editor's **Save** to change a source
file. A report does not save document edits.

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

## Compose expressions

In **Node groups**, select an expression on the result row. **Select inputs**
finds its upstream expressions up to a particle write. Check or uncheck
individual nodes to refine the selection. Choose the result again if needed.
The diagram shows up to four neighbors on either side. Use the socket and
consumer rows for further connections.

Give the group a name and click **Create group**. A group has one result and
up to 16 named arguments. Connected nodes can be separated in the page list.
Expressions used by other branches stay in the parent and become inputs.
A selection that would move an attribute read across a write is rejected.
Node notes, layout and external consumers survive the edit.

**Enter group** opens a definition. Pick an input in the detail list and
enter a pin name. **Expose or rename pin** turns a literal, attribute or
parameter into an argument with its old value on every call. On an existing
argument it renames all internal references. **Expand this call** substitutes
the definition at just one call site. Linked modules keep their ownership.
Calls are inlined before evaluation. CPU and GPU instructions retain three
operands and the compiled instruction budget is unchanged.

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
fixed-step CPU simulation counters. Use the renderer profiler for GPU time.

## Reproduce a review without opening a window

~~~sh
art="$PWD/examples/tidelight/content"
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/bridge.xrstage" --tick 62 --set work=monitor --set work-value=0..210 --set work-do=capture --set work-report="$PWD/bridge-report.json" --check
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/currents.xrvfx" --set work=batch --set work-mark=Pulse --set work-mark=Foam --set work-field=capacity --set work-value=272 --set work-do=preview --check
bazel run //crates/xrack-game-editor:xrack-atelier -- --source "$art/bridge.xrstage" --root "$art" --set work=assets --set work-mark=bridge.xrstage --set work-report="$PWD/selection.json" --check
~~~

Other panel keys are `motion`, `groups` and `space`. Use `work-pick` for an
exact key or title, `work-query` for filtering and `work-seek` for a tick.
`work-list` loads a saved selection and `work-copy` accepts a destination
directory. Arguments run in order. `--check` reports the final state, and
`--snapshot` renders that state. Regenerate existing takes and simulation
checkpoints after changing the graph, controller or recording layout.

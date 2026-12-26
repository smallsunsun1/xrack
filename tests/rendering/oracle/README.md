# Frame comparisons

[The HUD](hud.xr) contains a clipped meter with a touch target, a translated panel and an optional warning. Each generated state goes to two retained components, a newly constructed AOT component and a new interpreter instance. The fresh instances each start with a new frame cache. They provide a full recomputation without sharing binding or layout history.

| Initial | Recolored and translated | Clipped and overlaid |
| --- | --- | --- |
| ![Green meter](golden/initial.png) | ![Red meter moved right](golden/translated.png) | ![Warning crossing the clip edge](golden/alert.png) |

The HUD runs both with its touch target and as a passive display. A separate recording light exercises partial damage away from the clipped panel. A fixed-layout `MovingMeter` exercises transform reprojection without the HUD's conditional placeholder nodes. The CPU suite checks that all three frame preparation paths execute on each backend. The GPU suite requires both backends to perform a partial draw.

The CPU suite compares geometry, clips, world transforms, visibility, enabled state and paint color. The touch oracle derives its expected hit region from the input numbers and checks points on both sides of the boundary. The GPU suite compares retained damage draws with full snapshots and compares both execution backends. At the illustrated checkpoints it also compares every RGBA byte with the stored PNG. These checks require an actual graphics adapter, which can be software Vulkan.

~~~sh
bazel test --config=fast-ui --nocache_test_results //tests:frame_consistency_test
bazel test --config=fast-ui --nocache_test_results --test_output=errors //tests:frame_golden_test
~~~

Use `--test_env=XRACK_TEST_SEED=42` to replay one sequence. On mismatch, inspect `actual.png`, `expected.png` and `difference.png` in the Bazel undeclared test outputs. Artifacts are grouped by scene. Red marks changed pixels. Inspect the reported worst pixel, peak RGB error, summed RGB error and alpha status. Generated HUD sequences also report the seed and step.

## Responsive layouts

[The responsive fixture](responsive.xr) moves an editor and a button between two visual hierarchies. Verify a stable mount, keyboard focus, undo, redo and click routing in both backends. The grid case combines column spans, percentage width, min/max constraints, wrapping, RTL and opposing anchors. The GPU test changes viewport width and device scale, compares a fresh layout to the incremental frame, measures the text again at the assigned width and converts a physical pixel back to a hit target. Returning to the original state must reproduce the initial pixels.

## Fonts, Canvas and 3D

The [rich scenes](scenes.xr) each render in their initial state, after an update, and after a return to the initial state. Generated Rust and the MLIR interpreter have separate renderer caches. The same-device checks require exact equality between the two backends and on the return to the initial state.

| Case | Initial | Updated |
| --- | --- | --- |
| Text | ![Regular and bold text](golden/font-initial.png) | ![Swapped weights and cropped outlines](golden/font-updated.png) |
| Canvas | ![Clipped curves and a ring](golden/canvas-initial.png) | ![Translated path and moving clear operation](golden/canvas-updated.png) |
| Spatial | ![Box, foreground sphere and column](golden/spatial-initial.png) | ![Rotated parent and overlapping sphere](golden/spatial-updated.png) |

- Text uses the repository's demo collection and outline font. The interpreter loads both files and the test checks their bytes against the AOT assets. The fixture uses characters covered by the embedded fonts.
- Canvas draws tiled gradients, a compound even-odd clip, cubic and quadratic curves, a translucent transformed shape, a stroked path, a shadow and a clear operation.
- The 3D view uses a fixed orthographic camera, directional light and nested transforms. A column is submitted after a closer sphere to exercise depth ordering.

The six 192 × 112 references were captured on macOS with Metal and visually reviewed. The [comparison code](pixels.rs) enforces exact alpha and two RGB limits. Each channel is measured in 8-bit steps. The second limit is the sum of absolute RGB differences across all pixels, divided by the pixel count. This bounds both a single bad pixel and small widespread color shifts.

| Reference | Maximum per channel | Maximum total per pixel |
| --- | ---: | ---: |
| HUD | 0 | 0 |
| Text | 1 | 0.125 |
| Canvas | 2 | 1 |
| 3D | 3 | 0.5 |

The negative controls check stale references and three deliberate DSL changes. A wrong font weight, missing clear operation or misplaced column must each render successfully and cause a visible change within the expected region. A compilation error fails the test.

## Reviewing baseline changes

The HUD PNGs are independent, unscaled, opaque 96 × 64 RGBA8 fixtures. The panel starts at (8,12) with an 80 × 40 clip. The 72 × 16 track starts at panel offset (4,4). The first fill is 40 pixels wide. In the second image the panel moves right by four pixels. In the last image an 88-pixel fill is clipped to 72 and a 28-pixel warning is clipped to 20. All edges are integer aligned. These baselines deliberately exclude fonts, fractional antialiasing and adapter-dependent lighting.

Review each change against the fixture, the difference image and the affected region. For a new adapter, inspect the failed comparison before changing the limits. Only replace an approved PNG together with its fixture change. The test runner never rewrites reference images.

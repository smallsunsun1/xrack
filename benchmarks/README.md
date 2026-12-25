# XRack benchmarks

Run from the repository root. Keep peer implementations, timing harnesses and comparison scripts here. [Regression tests](../tests/) own correctness assertions and can provide shared workloads through [test support](../tests/support/). Running the XRack suites does not require a Qt SDK.

| Workload | Entry point | What it measures |
| --- | --- | --- |
| [Compiler](compiler/) | `//benchmarks:compiler_benchmark` | Transform bindings, game queries and agent batching |
| [Runtime](runtime/) | `//benchmarks:item_property_benchmark` | Property lookups |
| [UI](ui/) | `//benchmarks:ui_frame_benchmark`, `//benchmarks:ui_text_benchmark`, `//benchmarks:transcript_layout_benchmark` | Preparation, table updates, text reflow and scrolling |
| [Drawing](gpu/) | `//benchmarks:drawing_benchmark`, `//benchmarks:gpu_bench` | Draw workloads and [headless GPU workloads](../docs/benchmarks/gpu.md) |
| [Retained items](paint_nodes/README.md) | `//benchmarks:paint_nodes_benchmark`, `//benchmarks:paint_window` | Offscreen drawing, native presentation and Qt Quick comparisons |
| [Charts](charts/README.md) | `//benchmarks:canvas_benchmark` | Canvas rendering and Qt Quick comparisons |
| [Driving simulator](../examples/driving_sim/guide.md) | `//benchmarks:driving_sim_bench` | Matched traffic replays with [Qt Quick 3D](driving_sim/) |
| [Spatial scenes](scene3d/) | `//benchmarks:scene3d_benchmark` | Readback and projection costs |
| [Worlds](world/) | `//benchmarks:world_gpu_bench`, `//benchmarks:xrg_world_gpu_bench`, `//benchmarks:city_gpu_bench`, `//benchmarks:city_window` | Crowd, city and render graph workloads |
| [MLIR](mlir/) | `//benchmarks:plan_bench` | Render graph planning |

## Run one case

```sh
bazel test -c opt //benchmarks:compiler_benchmark --nocache_test_results \
  --test_arg=--ignored --test_arg=benchmark_transform_binding \
  --test_arg=--nocapture --test_output=all
```

Manual Bazel targets require an explicit label. Some Rust harnesses also mark timed cases `#[ignore]`. To see those cases, build the target and run its binary with `--ignored --list`. Use the same optimization mode, backend, resolution and input for each comparison. Check pixels or checksums first and report CPU preparation, GPU waits and presentation separately.

See [benchmark recipes](../docs/benchmarks/README.md) for individual commands, [profiling](../docs/testing/profiling.md) for traces and [the CI inventory](../tests/ci_suites.bzl) for automated checks. The game-specific entry points remain with their simulations and parity tests. See [Beacon Relay](../examples/beacon-relay/planner_benchmark.rs), [Ironwood](../examples/ironwood/frame_bench.rs), [the map editor](../examples/game-editor/world_bench.rs) and [the game runtime](../crates/xrack-game/world_bench.rs).

## 10,000 moving helicopters on Metal

Build the optimized [driving simulator benchmark](../examples/driving_sim/guide.md)
and use the same Qt 6.8.3 macOS SDK with Quick 3D, Timeline and Balsam.
Choose a new output directory. Optionally pass `--baseline /path/to/previous/driving_sim_bench`
to check a second XRack build against the same trace and snapshots.

```sh
bazel build -c opt --repo_env=CARGO_BAZEL_ISOLATED=false //benchmarks:driving_sim_bench
python3 benchmarks/driving_sim/fleet.py --qt "$QT_PREFIX" \
    --output .tools/helicopters --repeats 3 --frames 48
```

The fixture generates an indexed GLB with four opaque materials and 10,948
triangles. Four groups share 2,500 placements. All aircraft translate together
under a fixed orthographic camera, with rigid rotors, two directional lights,
4× MSAA and a 2348 × 1100 target. There are no texture maps, shadows or LOD
changes. XRack interprets the fixture and Qt replays its transforms using
Quick 3D instancing. The runner verifies every frame's instance count and
checks all 10,000 grid cells in the first and midpoint images. XRack must repeat
its pixels exactly. Qt must repeat coverage and alpha, and the report counts
RGB changes. Lighting can differ between engines.

Read `summary.json` for median per-run P50 and P95 after a full warm replay.
Render time includes command recording, submission and waiting for GPU
completion. Preparation includes interpreter updates or Qt's JSON-to-instance
conversion. Neither measurement includes display presentation. The last
trace and RGBA images are retained along with all timing samples.

### Native UHD and frame delivery

Add `--uhd` to the fleet command for a 3840 × 2160 render target with 4×
MSAA. The orthographic height changes from 156 to 192 to keep the entire
grid visible at 16:9. Compare runs at the same size. The generated
`fleet.xr` and `vehicle.glb` in the output directory are a runnable pair.

To measure sustained completion with two frames in flight, run the following
from the repository root after the fleet comparison.

```sh
bazel-bin/benchmarks/driving_sim_bench --source .tools/helicopters/fleet.xr \
  --backend interpreter --workload intersection --pixel-ratio 2 --uhd \
  --frames 120 --queue-depth 2 --output .tools/helicopters/queue
```

The queued run warms up for a full replay and drains its queue before the
timer starts. Its `queued.json` reports completed frames per second including
simulation, submission and final drain. Add `--verify-pixels` in a separate
run to get ordered hashes instead of throughput. Queue depth one still
allows the CPU to prepare the next scene while the GPU finishes drawing.

### Recording fixed-step replays

Use `--rgba-stream` on the driving benchmark or the queued Ironwood
benchmark to pipe tightly packed RGBA8 frames to a video encoder. Capture
and timing are separate runs. For example, record eight seconds of battle
with three samples per simulation tick at 20 ticks per second.

```sh
bazel build -c opt //examples/ironwood:frame_bench
bazel-bin/examples/ironwood/frame_bench --window-replay --uhd \
  --battle-size 32 --quality native --queue-depth 2 --samples-per-tick 3 \
  --skip 72 --warmup 8 --frames 160 --rgba-stream | \
  ffmpeg -f rawvideo -pix_fmt rgba -s 3840x2160 -r 60 -i pipe:0 \
    -pix_fmt yuv420p -c:v libx264 -crf 17 ironwood.mp4
```

The encoder sets the playback rate. Use `--retire-trace` without capture
to measure actual Ironwood frame delivery offscreen.

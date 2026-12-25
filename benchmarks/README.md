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

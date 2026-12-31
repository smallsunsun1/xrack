# XRack documentation

| Goal | Start here | Follow up |
| --- | --- | --- |
| Build an app | [Cargo](cargo.md) or [build from source](development.md) | [Editor and preview](editor.md), [live sessions](live-sessions.md) |
| Write a view | [Language](language.md), [controls and layout](controls.md) | [Models](models.md), [custom items](custom-items.md) |
| Integrate a host | [Desktop](desktop.md), [mobile](mobile.md) | [Mobile SDK](mobile-sdk.md), [bindings](../bindings/README.md) |
| Build a game | [Game development](game-development.md), [game kits](game-kits.md) | [Cargo games](cargo-game.md), [ECS](ecs.md), [sessions](game-sessions.md), [workflows](game-workflows.md) |
| Render a scene | [3D](scene3d.md), [GPU worlds](gpu-world.md) | [Open worlds](open-world.md), [ray tracing](ray-tracing.md) |
| Prepare a game for distribution | [Readiness checks](game-readiness.md) | [Production](engine-production.md) |
| Understand the engine | [Architecture](architecture.md), [compiler dialects](../mlir/README.md) | [Contributor map](contributing/architecture-map.md) |
| Follow a frame to the GPU | [Render dependency graphs](architecture.md#render-dependency-graphs), [RDG walkthrough in Chinese](rdg.zh-CN.md) | [Graph API and inspection](../mlir/docs/FrameGraph.md), [validation](../mlir/docs/FrameGraphValidation.md) |
| Release or upgrade | [Release checks](release.md) | [Migration guides](migration/) |

## Test and measure

- [Write an application test](testing/README.md) or [add an engine regression](contributing/testing.md). The [suite index](../tests/README.md) maps features to Bazel labels.
- [Validate mobile hosts](testing/mobile.md) with the appropriate simulator or device.
- [Profile a frame](testing/profiling.md) to separate application updates, layout, drawing and presentation.
- [Run benchmarks](benchmarks/README.md), [validate a GPU](benchmarks/gpu.md) or [compare native implementations](../benchmarks/README.md).

## Contribute

Start with [your first patch](contributing/getting-started.md). Choose a [control](contributing/first-control.md), [built-in function](contributing/first-builtin.md), [MLIR pass](contributing/first-mlir-pass.md) or [game system](contributing/first-game-system.md). Read the [development conventions](../AGENTS.md) before changing a public API.

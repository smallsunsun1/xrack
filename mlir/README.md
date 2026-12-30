# XRack MLIR

Start with the [UI compiler pipeline](../docs/architecture.md#mlir-pipeline) for code generation and live preview. See [renderer builds](docs/ImageGraph.md#application-builds) for live and offline XRG/XRS compilation, and [unified scenes](docs/UnifiedScene.md) for the integration with Ironwood.

XRack follows the LLVM convention of declaring operations and public interfaces under `include/`, implementing them in `lib/`, and placing executables in `tools/`.

| Dialect | Source of truth | Implementation | Passes |
| --- | --- | --- | --- |
| `xr` for UI components, properties and expressions | [Xrack.td](include/xrack/Dialect/XR/IR/Xrack.td) | [XR/IR](lib/Dialect/XR/IR) | [Declarations](include/xrack/Dialect/XR/Transforms/Passes.td) and [transforms](lib/Dialect/XR/Transforms) |
| `xrg` for render tasks, dependencies and lighting schedules | [XRG.td](include/xrack/Dialect/XRG/IR/XRG.td) | [XRG/IR](lib/Dialect/XRG/IR) | [XRG/Transforms](lib/Dialect/XRG/Transforms) |
| `xrs` for compute kernels and shader operations | [XRS.td](include/xrack/Dialect/XRS/IR/XRS.td) | [XRS/IR](lib/Dialect/XRS/IR) | [XRS/Transforms](lib/Dialect/XRS/Transforms) |

## Choose an entry point

- **Validation.** The [XR verifiers](lib/Dialect/XR/IR/Verify) check control placement, bindings, callbacks, geometry and physics. Several transforms share [property analysis](lib/Dialect/XR/Analysis/PropertyAnalysis.cc).
- **UI transforms.** Start with [constant folding](lib/Dialect/XR/Transforms/ConstantFolding.cc), [geometry folding](lib/Dialect/XR/Transforms/GeometryFolding.cc), [scene planning](lib/Dialect/XR/Transforms/ScenePlan.cc) or [visual caches](lib/Dialect/XR/Transforms/VisualCache.cc).
- **Pass order.** [XrackPipeline.cc](lib/Pass/XrackPipeline.cc) assembles the UI pipeline using TableGen factories. [RenderPipelines.cc](lib/Pass/RenderPipelines.cc) selects XRG scheduling, lighting and XRS shader passes.
- **Output.** [Execution plans](lib/Target/ExecutionPlan/Bytecode.cc) encode schedules. For the [Naga backend](docs/Naga.md), offline and runtime tools share a [C++ instruction encoder](lib/Target/Naga/Instructions.cc). [Rust builds the Naga module](bindings/rust/graph/naga_ir/mod.rs).
- **Native boundaries.** [C declarations](include/xrack-c) pair with [C API implementations](lib/CAPI). [xrack-mlir](../crates/xrack-mlir/src/module/builder.rs) owns the shared context and SSA lifetime wrappers. [Rust graph bindings](bindings/rust) provide graph declarations, compilation and caching.
- **Tools.** [xrack-tblgen](tools/xrack-tblgen) and [rust-op-tblgen](tools/rust-op-tblgen) generate the operation tables and typed builders. The [MLIR language server](tools/xrack-mlir-lsp-server) directory includes the upstream patches and repository rules.

## Build and verify

[UI libraries](build/xr.bzl) and [rendering libraries](build/render.bzl) have separate build rules. [BUILD.bazel](BUILD.bazel) exposes the compiler, bindings, SDK and LSP targets. [xrg/BUILD.bazel](xrg/BUILD.bazel) includes the rendering tools and compatibility labels. [xrs-shader](docs/Authoring.md) imports WGSL, prints MLIR and exports editable WGSL.

Generated C++ headers and TableGen fragments mirror the `include/` tree. Find `xrg_ops.rs`, `xrs_ops.rs`, `plans.rs`, offline `xrs_ir.rs` and live `xrg_ffi.rs` under `$(bazel info bazel-bin)/mlir/bindings/rust/`. Change the source declarations and regenerate these files with Bazel.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test //mlir:operation_schema_test //tests:mlir_pass_test \
    //tests:mlir_filecheck_test //tests:mlir_lsp_test
bazel test --config=render-mlir //mlir/xrg:plan_test \
    //mlir/xrg:builder_types_test //crates/xrack-renderer-wgpu:xrs_shader_test
bazel build //mlir/xrg:xrg-opt //benchmarks:plan_bench
```

Review [operation coverage](test/Dialect/XR/operation_schema_test.rs), [IR fixtures](../tests/mlir/cases), [graph plan tests](bindings/rust/graph/tests.rs) and [benchmark automation](../benchmarks/mlir/render_graph.py).

## Rendering experiments

| Question | Guide |
| --- | --- |
| How do the graph and shader compilers interact? | [Render graph](docs/RenderGraph.md), [runtime selection and materials](docs/AdaptiveRendering.md) |
| How do I tune a sampling kernel? | [Loop unrolling and bounds checks](docs/Window.md), [workgroup tuning](docs/Workgroup.md), [runtime workload changes](docs/DynamicWindows.md) |
| Which passes can share work or storage? | [Image dependencies](docs/ImageGraph.md), [shader fusion](docs/EffectFusion.md), [two-dimensional filters](docs/TileFusion.md), [neighborhood sampling](docs/Neighborhood.md) |
| Does the optimization improve the full frame? | [Forward views and lighting](docs/ForwardView.md), [frame profiles and camera cuts](docs/FrameProfile.md), [mixed visibility](docs/MixedVisibility.md) |
| How do the rendering paths compare with Unreal Engine? | [Rendering architecture comparison](docs/UnrealRendering.md) |

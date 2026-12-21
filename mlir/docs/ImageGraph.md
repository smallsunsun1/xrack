# Planning multi-pass images with XRG

The experimental renderer can pass a chain of Scene3D color effects to XRG for joint planning of dependencies, redundant work, draw order and temporary textures. Graph planning alone still issues a separate draw for each retained node. Enable [Cross-Shader Fusion](EffectFusion.md) to eliminate eligible intermediate textures.

## Configuration

Use targets that depend on `//crates/xrack-renderer-wgpu:xrg_renderer`, along with `--define=xrg_live=true` for compilation. The following switches are independent of each other and are disabled by default.

| Settings | Behavior |
|---|---|
| `XRACK_XRG_EFFECTS=mlir` | Perform image operations using TableGen, carry out graph optimization, and execute after verifying the plan |
| `XRACK_XRG_EFFECTS=fuse` | Try to fuse continuous per-pixel effects after image deduplication and before texture allocation |
| `XRACK_XRG_EFFECTS=rust` | Use the independent Rust reference planner, reusing the same rendering and texture allocation logic |
| `XRACK_XRG_COMPILE=async` | The missed plans in Tokio’s backend calculations will continue to follow the original rendering order during the initial waiting period |
| `XRACK_XRG_DUMP=1` | Output the image of the new plan, dispatch, texture slots, and planning time |

The regular Rust renderer does not rely on XRG. Both experimental planners are enabled in the real-time experiment targets, and can be directly compared.

## From effect declarations to a native pipeline

[The special-effect route is…](../../crates/xrack-runtime/src/scene3d/effect.rs) has already resolved the name to a specific producer. If no input is specified, it will read the previous result stated in the declaration. For inputs that have not been resolved, they will be returned to their original form. Outputs with the same name will have different version IDs. Even after optimization, input values can still be found using the previous build number.

[renderer adaptation layer](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/mod.rs) converts these inputs for [RenderGraph::plan_images](../bindings/rust/graph/images.rs). Each `Op::Raster` denotes an immutable image version. The graph retains input order and repeated operands. Full equality of the primary input source, shader source, intensity, parameter bit patterns, buffer presence and sampler state defines one group. Dimensions and the actual device format define another. The attachments here are single-sample 2D textures with one mip and identical usage flags.

```rust
use xrg_plans::graph::{Backend, Op, RenderGraph, images::ImageDesc};

let mut graph = RenderGraph::default();
let a = graph.add("left", Op::Raster, &[])?;
let b = graph.add("right", Op::Raster, &[])?;
let out = graph.add("join", Op::Raster, &[a, b])?;
graph.output(out)?;
let filter = ImageDesc { kernel: 1, storage: 1 };
let join = ImageDesc { kernel: 2, storage: 1 };
let (plan, timing) = graph.plan_images(&[filter, filter, join], Backend::Mlir, true)?;
assert_eq!(plan.bindings[0], plan.bindings[1]);
assert_eq!(plan.tasks, 2);
assert_eq!(plan.slots, 2);
```

The graph-level API requires that the caller ensures that the same non-zero kernel, identical storage, and ordered input generate equivalent results. Any differences in external inputs and sampling states must be reflected in the kernel configuration. A kernel value of 0 disables merging, but the corresponding output root still needs to be declared. A storage value of 0 indicates a target provided by the caller, which is forcibly retained and does not participate in slot reuse. Resources with different uses must use different storage values. Access with variable aliases is not suitable for this interface.

## Planning passes

[Images.cc](../lib/Dialect/XRG/Transforms/Images.cc) is responsible for the transformation, while [RenderPipelines.cc](../lib/Pass/RenderPipelines.cc) is in charge of the combination.

1. In `xrg-fold-images`, private results that have no consumers are removed from the end in reverse order. Then, equivalent results are merged according to the execution direction. Subsequent nodes immediately obtain the standardized producer, so all results in the same branch can be merged. In `xrg.producers`, the actual producers are specified by their original IDs. −1 indicates that the result is useless.
2. `xrg-fuse-images` only applies to the stages that have been proven to have per-pixel access. The predecessors in the group are recorded using `xrg.previous`, and only the target texture at the lowest level is required. The regular planning mode does not mark the fusion stage.
3. `xrg-schedule-images` compares the order of declarations and the order of traversal based on dependencies. The arrangement is only done when the peak values of all texture specifications do not increase, and at least one specification decreases. The order is preserved for nodes that have external writes or are not allowed to be shared. Currently, two candidates are compared, without exhaustively listing all topological orders.
4. `xrg-assign-images` calculates the last read in the final execution order. The same texture cannot be reused for input and output within the same pass. Only after the consumer's execution is completed can the slot be used by subsequent results of the same specification. The exported results are retained until the end of the diagram. `xrg.last` uses an execution position starting from zero, and the exported values use the original number of nodes in the diagram. `xrg.slot` is a reusable physical texture identifier.

[C ABI](../include/xrack-c/Render.h) returns the producer, execution position, last read position, and physical slot. Rust independently calculates reachability, equivalence relations, and slot plans. Only after a consistent comparison is the result passed to wgpu. The verification time is included in the MLIR planning time.

## Caching and fallback

Each Effects instance can retain up to 16 plans. The keys contain ordered dependencies and equivalent groups. Similar parameters that change together, as well as dimensions that remain the same within the same group, can reuse the plans. If only one branch changes, causing a change in the equivalent relationship, the plans need to be reselected or generated. Each execution uses the same Shader, actual parameters, and dimensions as before.

[Actual execution entry point](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/mod.rs) first tries to reuse textures from the attachment pool. It excludes current inputs, draw targets and textures still used by retained frames. Matching external capture targets receive the output directly and stay outside the temporary pool. All required device pipelines are checked before drawing. A failure preserves the previous output and the existing invalid-effect handling.

The first batch supports per-pixel texture effects, original images, previous results, named inputs, and additional buffers for the current frame. Historical frames, clocks, cameras, depth data, surface data, custom vertices, external textures, and named uniforms are retained in their original paths. Fusion across shaders is only applicable to the supported per-pixel subsets within the frame. There is no allocation for cross-frame aliases.

## Results

Apple M1 Max, Metal, offscreen RGBA16Float. Testing with deterministic textures and hand-drawn effects, calling the actual Effects::render. Four paths, each with 8 warm-ups, balanced rotation for 24 rounds, with 8 processes. 192 measurements per group, totaling 4,608 viewport GPU timers. Counting the total time for each Pass of the GPU, excluding incomplete frames and window rendering.

| Input | Original order: microseconds | Rust planning in microseconds | MLIR planning: µs | Manually organize in microseconds | MLIR pairing discount |
|---|---:|---:|---:|---:|---:|
| Duplicate branch: 960×540 | 443.81 | 355.75 | 355.29 | 354.13 | 20.22% |
| Repeat branch: 1920×1080 | 826.02 | 612.02 | 610.71 | 615.67 | 26.00% |
| Merge tree: 960×540 | 716.19 | 710.33 | 709.92 | 712.25 | 0.45% |
| Merge tree: 1920×1080 | 3119.87 | 2972.98 | 2904.71 | 2909.54 | 6.26% |
| Sorted chain: 960×540 | 352.67 | 355.33 | 352.94 | 355.94 | −0.41% |
| Sorted chain: 1920×1080 | 608.94 | 608.58 | 610.90 | 607.85 | 0.43% |

The elapsed time is taken as the median value. The paired reduction is based on the median value of `1 − MLIR time / original order time` in the same round. For 1080p, one unnecessary rendering is removed from the repeated branches, and two equivalent renderings are merged. The number of operations is reduced from 8 to 5, with improvements in all 8 processes. The number of attachments for the first frame is reduced from 4 to 3, and the logical allocation amount is decreased from 41,472,000 bytes to 37,324,800 bytes. A branch parameter can be restored to 7 renderings when it is different.

The 15 rendering operations during tree merging were all retained. The number of triangles decreased from 9 to 5 at 1080p resolution, and the logical allocation volume decreased from 149,299,200 bytes to 82,944,000 bytes, saving approximately 63.28 MiB. The median reduction in the number of triangles within 8 processes ranged from -4.82% to 10.53%. It is not guaranteed that reordering will always lead to an improvement in performance. The number of bytes is calculated based on the texture descriptor, and the driver's allocation granularity and the system's memory occupancy have not been measured.

For the optimized 1080p chain, median CPU recording time rose from 67.73 to 70.96 µs. Isolated planning took about 1.83 µs in Rust and 10.92 µs in MLIR for the repeated branch. The merged tree took 3.35 and 23.31 µs respectively. These timings include graph construction and plan validation but exclude shader compilation and device pipeline creation. Before timing, all four paths read back and compared every floating-point RGBA channel. Both planners execute equivalent plans. The gains come primarily from less work and shorter texture lifetimes.

## Reproduce the comparison

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_output=errors \
  --test_env=XRACK_XRG_EFFECTS=mlir //mlir/xrg:plan_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --define=xrg_live=true bazel-bin)/crates/xrack-renderer-wgpu/xrg_renderer_test"
out="$(mktemp -d)"
XRACK_XRG_DUMP=1 "$bin" --nocapture --test-threads=1 custom_effect::graph > "$out/check.log" 2>&1
for n in 0 1 2 3 4 5 6 7; do
  XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_effect_graph > "$out/run-$n.log"
done
```

[Regression and baseline code](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests/mod.rs) also covers cases where the width and height are not fixed, runtime parameters change, invalid Shader codes, asynchronous generation plans, external targets, and using the last output as the original input again.

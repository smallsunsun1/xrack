# Optimizing WGSL sampling loops with MLIR

The experimental input is the existing [SSAO softening function: soften](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion.wgsl) of the renderer. It applies weighting to neighboring regions based on the depth difference. The original shader continues to be responsible for generating occlusion values, and the optimization only affects the subsequent softening stage. You can verify the handling of different functions and local variable names by using [Example of independent box filtering](../examples/window.wgsl).

## Integration and fallback

Use experimental applications that depend on `//crates/xrack-renderer-wgpu:xrg_renderer`, along with `--define=xrg_live=true`. Set up before running

```sh
export XRACK_XRG_AO=predicate
export XRACK_XRG_COMPILE=async
```

`XRACK_XRG_AO` is disabled by default. The scene also requires enabling ambient occlusion and setting a positive blur strength. Sampling only occurs when blur dispatch is actually used. [Renderer](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion/mod.rs) retains the number of bindings and Dispatch calls. The fixed strategy follows the 8×8 workgroup structure. There is one MLIR optimization program for radius 1 and another for radius 2. The blur strength is a dynamic uniform value. [Tokio Backend Compilation](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs) shares the compilation threads with Bloom. Preferential reuse is applied to existing variants. Otherwise, the original shader is used.

Enable [Workgroup dynamic optimization](DynamicWindows.md) based on `predicate`, using `XRACK_XRG_AO=tune`. Supports independent real-time calibration and cross-process decision caching.

## Compilation

1. [Naga Importer](../bindings/rust/graph/naga_ir/window.rs) identifies a two-layer signed integer loop within a Compute entry. The two counters must be independent of each other, with the range being `-r..=r`, and the step size is 1. It matches the Naga expression and statement structure. The radius value can be between 1 and 3. If the actual value does not match, the original loop will be executed.
2. [TableGen definition](../include/xrack/Dialect/XRS/IR/XRS.td) distinguishes between capture values, arithmetic expressions, memory reads, writes, and control flows. Ordinary vectors, type conversions, and mathematical expressions continue to use the original Naga expression template. The i32 tokens in XRS represent their SSA dependencies. The exported data must be used together with the original module. Control flows, inductive variables, and selections have explicit semantics in MLIR.
3. [Window: Pass](../lib/Dialect/XRS/Transforms/Window.cc) constructs `scf.for` and `scf.if`. Expand from the inside out using LLVM MLIR's `loopUnrollFull`, maintaining the original order of accumulation. Normalize and perform CSE folding for constants and eliminate redundant calculations.
4. Boundary optimization requires identifying the precise coordinates of `pixel.xy + (x, y)` and testing the upper and lower bounds of the shortcut. MLIR checks that the offset is indeed a two-inductance variable, with a symmetric range of values, and a step size of 1. Fast paths are used only when the entire window is valid and can be represented using signed integers. For surrounding pixels, images with smaller sizes than the window, and changes in radius, the original logic is still used.
5. The conditional selection transformation only processes local f32 updates that can be safely computed in advance. When sampling, the old value is chosen instead of the new one. Condition-based protection for buffer reads and writes is preserved. Global writes in the program, condition-protected buffer accesses, and unknown expressions will not be executed in advance by this transformation.
6. [Exporter](../lib/Target/Naga/Schedule.cc) and [TableGen command](../include/xrack/Target/Naga/Schedule.td) reconstruct the Naga scope. The runtime directly uses the verified Naga module. The offline Writer can output WGSL for verification.

| Option | Enabled optimizations |
|---|---|
| `fixed` | Set fixed upper and lower bounds for the loop, and retain the loop along with single-point checks |
| `unroll` | Expand two more levels of loops, and fold the constant offsets |
| `interior` | Added proof of the effectiveness of the entire window. The internal boundary checks at each point were omitted |
| `predicate` | Then, the local accumulation that meets the conditions can be rewritten as `arith.select` |

In the 5×5 example, unrolling produces 75 `scf.if` operations for per-sample conditions. Bounds optimization leaves 25. Conditional selection eliminates `scf.if` inside the loop, and the two accumulators generate 50 `arith.select` operations. These counts describe the fast path in IR. The final shader retains entry guards and dynamic fallback.

This importer only covers the structured computation loops here. Inner function calls, any control flow, barriers, texture sampling, and atomic operations are not currently within the scope of this importer. Additional storage reads can prevent the corresponding conditional selection. The offline tool will report an error if it encounters unsupported loops. Even after compilation, there may still be differences due to the floating-point contraction and reordering on the GPU.

## Fixed workgroup measurements

Apple M1 Max, Metal. For comparison, the production WGSL is used as a reference. The input consists of deterministic synthesized AO values, slope depth, depth discontinuities, and voids. In sparse scenarios, approximately three-quarters of the 32×32 blocks are cleared. The size refers to the actual AO buffer size. Each cell has 8 independent processes, with each process undergoing 14 warm-ups, followed by 42 balance rounds. There are 14,112 GPU timestamps for the seven paths. The table shows the median values for each path, measured in microseconds.

| Radius | Buffering and Overlaying | Original WGSL | Dead radius of writing | fixed | unroll | interior | predicate | Handmade version dedicated to specific uses |
|---|---|---:|---:|---:|---:|---:|---:|---:|
| 1 | 960×540, high resolution | 102.54 | 102.46 | 100.94 | 74.67 | 47.88 | 44.25 | 44.21 |
| 1 | 1920×1080, high resolution | 378.42 | 377.96 | 371.29 | 269.17 | 151.27 | 139.08 | 138.12 |
| 1 | 1920×1080, sparse resolution | 133.50 | 133.46 | 133.06 | 109.67 | 82.29 | 80.62 | 80.79 |
| 2 | 960×540, high resolution | 232.88 | 232.75 | 226.27 | 166.04 | 119.96 | 85.38 | 89.54 |
| 2 | 1920×1080, high resolution | 892.50 | 892.33 | 866.21 | 632.83 | 419.25 | 284.62 | 300.02 |
| 2 | 1920×1080, sparse resolution | 258.06 | 258.42 | 252.69 | 190.21 | 168.17 | 121.08 | 128.52 |

[Seven-way testing](../../crates/xrack-renderer-wgpu/xrs_window_test.rs) includes [A handmade version, written and compiled independently](../../crates/xrack-renderer-wgpu/xrs_window_reference.wgsl), which also uses internal fast paths and expanded rows. The comparison of fixed write radius only modifies one statement in the test input. For each round of paired calculations, `1 - predicate / original` shows a median decrease of 39.60% to 68.13%. The difference between 3×3 and the hand-written version is less than 1%, while the time for 5×5 is reduced by 4.64% to 5.83%. This indicates that cyclic transformations are actually beneficial, and hand-written methods can also achieve similar results. The measurements do not include complete AO evaluation, complete frames, or window rendering.

For each strategy, first clear the output and readback the entire buffer. Compare this with the original implementation. The `fixed` and `unroll` of the large image benchmark have identical values at each bit level in the local machine. The maximum absolute error of `predicate` is 2.3842×10⁻⁷, with a maximum of 7 ULP. The depth and header of all paths are consistent. The readback also covers images that are smaller than the window size, non-integer workgroups, radius mismatches, and WGSL export readbacks. It is asserted that the absolute error of AO does not exceed 10⁻⁶, and there is no claim of cross-hardware bit-level consistency.

The cold pipeline test rotated 27 new processes across three variants, 9 per variant, with the system Metal cache intact. Original WGSL took a median 1.004 ms of CPU time. `predicate` took 2.890 ms for 3×3 and 4.140 ms for 5×5, including parsing, compilation, validation and pipeline creation but excluding device initialization and dispatch. Dividing extra CPU time by the paired GPU savings and rounding up gives 8 and 6 uses for dense large images. Across six inputs the break-even range was 6 to 36 executions. This estimate ignores CPU/GPU overlap and driver cache misses. Count actual AO executions when static frames reuse earlier results.

## Reproduce the results

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --config=xrs-wgsl \
  --test_env=XRACK_XRG_AO=predicate --test_env=XRACK_XRG_COMPILE=async \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
bin="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)"
src=crates/xrack-renderer-wgpu/src/scene3d
out="$(mktemp -d)"
"$bin/mlir/xrg/xrs-shader" --kind window --entry soften --radius 2 \
  --strategy predicate -i "$src/screen_depth.wgsl" -i "$src/occlusion.wgsl" \
  --emit after > "$out/soften.mlir"
"$bin/mlir/xrg/xrs-shader" --kind window --entry box_filter --radius 2 \
  --strategy predicate -i mlir/examples/window.wgsl > "$out/box.wgsl"
testbin="$bin/crates/xrack-renderer-wgpu/xrs_pixels_test"
XRACK_WINDOW_DUMP="$out" "$testbin" --nocapture --test-threads=1 xrs_window_test
for n in 1 2 3 4 5 6 7 8; do
  "$testbin" --ignored --nocapture benchmark_window > "$out/run-$n.log"
done
for n in 1 2 3 4 5 6 7 8 9; do
  for offset in 0 1 2; do
    XRACK_WINDOW_RADIUS=$(((n+offset)%3)) "$testbin" --ignored --nocapture window_startup
  done
done
```

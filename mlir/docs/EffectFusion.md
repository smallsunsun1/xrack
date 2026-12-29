# Combining color effects in one GPU draw

This guide describes same-pixel fusion in `XRACK_XRG_EFFECTS=fuse`. See [Neighborhood sampling and shared memory blocks](Neighborhood.md) for blur fusion, shared input branches and depth selection based on GPU feedback.

## Planning, compilation and execution

Suppose the developer has written three WGSL files, named [Gain](../examples/effects/gain.wgsl), [curve](../examples/effects/curve.wgsl), and [Shading](../examples/effects/tint.wgsl). The subsequent layer only reads the same pixel from the previous layer.

| Step | Input | Output |
|---|---|---|
| Planning | Three-layer declaration, texture specifications, and read/write dependencies | Decide which rendering to keep, the order of execution, and which results should be written to the texture |
| Compilation | The stages that were retained, handwritten Shader codes, and device capabilities | Combine the three layers into a single entry point, verify the Naga module, and create the wgpu pipeline |
| Execute | Ready pipeline, input texture, and frame parameters | Draw on the GPU once, and write the final result to the attachment |

When only [Image planning](ImageGraph.md) is used, the three calculations are different, still requiring 3 rendering passes. The temporary textures can be reused alternately. After enabling fusion, the three calculations are retained, and the intermediate colors are stored within the pixel invocation, eliminating the need for two writes and subsequent sampling. The current chain only requires 1 output texture. The blurring that occurs between two layers of grouping requires reading surrounding pixels. In this case, the images before and after blurring are retained. The entire chain reduces from 7 rendering passes to 3.

## Enable fusion

Use `--define=xrg_live=true` in targets that depend on `//crates/xrack-renderer-wgpu:xrg_renderer`. This can be set before starting the application

```sh
export XRACK_XRG_EFFECTS=fuse
export XRACK_XRG_COMPILE=async
export XRACK_XRG_DUMP=1
```

The first item is to enable fusion. The second item is optional. It allows for enabling Tokio background compilation. The third item is optional. It outputs IR before and after XRG planning and XRS transformation. Use `XRACK_XRG_EFFECTS=mlir` for image planning only, and use `rust` with the Rust reference planner. The default renderer retains the original rendering path.

In [Compilation slot](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs), Tokio's `spawn_blocking` is used, with native-blocking worker threads handling time-consuming synchronization tasks. Each plan is submitted only once. The worker threads analyze dependencies within their own MLIR context, construct the fused Naga IR, and create the device pipeline. The rendering thread does not wait for results. It still renders as declared in the original declaration when the cache is missing. Creating device resources for the first time through the regular path may still incur costs. After the background tasks are completed, subsequent requests read the complete plan and pipeline, bind the parameters of the current frame, and record GPU commands. Explicit waiting for the GPU is only required in test code.

The cache is divided by topology, equivalent groups, and the shader source code being analyzed. There is a limit of 16 copies per frame. The parameters and mixing intensity of each frame are still uploaded via uniform, and animations from the same equivalent group do not need to be recompiled. Rewriting the source code will cause the corresponding cache to become invalid. The cache is only reused within the current Effects instance, and the driver binary is not saved.

## Conditions for fusion

1. [Naga Importer](../bindings/rust/graph/naga_ir/effects/mod.rs) parses the entire effect module, recognizes `scene_effect(uv: vec2f) -> vec4f` and requires `scene_color` to receive the current UV directly. It permits immutable local values, scalar and vector operations, construction, casts, local conditional branches, `scene_size()` and `scene_effect_parameters()`. Unknown calls, UV offsets or permutations, derivatives, direct texture access, mutable state and discard prevent fusion.
2. [XRG’s xrg-fuse-images](../lib/Dialect/XRG/Transforms/Images.cc) runs after deduplication and before dispatch and texture allocation. It merges adjacent, compatible nodes when each producer has one user and each draw reads at most one image. Exports, shared reads and external writes end a group. The current scheduling budget is 32 stages per program. Longer chains continue in additional programs. The Rust planner independently checks the fusion links and texture slots. [Offline packages](ImageGraph.md#offline-effect-packages) use the same batch budget.
3. [XRS](../include/xrack/Dialect/XRS/IR/XRS.td) uses `xrs.apply_effect` to represent function calls, `xrs.materialize` represents image boundaries, and `xrs.half_color` retains the RGBA16Float storage conversion. [Pixel Fusion Pass](../lib/Dialect/XRS/Transforms/PixelFusion.cc) eliminates the unnecessary image boundaries. Each layer is connected to its independent scope through Naga handles. The intermediate layers still process alpha clipping, pre-multiplying, intensity mixing, half-precision rounding, and anti-pre-multiplying during the next layer's reading in the original order.
4. [Actual executor](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/mod.rs) uses the input route of the upper layer and the output target of the lower layer. The fusion entry continues to use the same binding as before. The 2nd uniform retains a 48-byte host prefix, followed by the addition of `vec4f(parameters.xyz, strength)` in sequence, with 16 bytes per layer, including the upper layer. The strength of the host prefix is based on the strength of the upper layer.

Fusion applies to same-frame RGBA16Float color chains. Stages that depend on history, external inputs, a clock, depth or named uniforms keep their original execution path. If compilation or pipeline validation fails, the renderer can execute the original shaders.

The compiler preserves the half-float conversion at each removed write. Both the live and offline pipelines can specialize `XRS_TRUNCATE_STORE` for NVIDIA Vulkan and llvmpipe. The default path uses `quantizeToF16`. The long-chain GPU regression compares 11 and 33 successive gain stages with the original attachments before display conversion. This catches small differences that can accumulate across multiple passes.

## Inspect the generated shader

Each input file is an independent `scene_effect`. The function names can be the same. In the offline mode, if the user has selected a color chain with the same size and for a single consumer, sampling methods that cannot be proven will be rejected. Save the files to a new file for further editing.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
tool="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/mlir/xrg/xrs-shader"
out="$(mktemp -d)"
for emit in before after wgsl; do
  "$tool" --kind effects --metal --emit "$emit" \
    -i mlir/examples/effects/gain.wgsl \
    -i mlir/examples/effects/curve.wgsl \
    -i mlir/examples/effects/tint.wgsl > "$out/chain.$emit"
done
```

`--metal` selects Metal storage rounding simulation, and uses Naga's half-precision quantization operations when omitted. The Naga module is directly submitted during runtime, without the need for source code export configuration.

## Offscreen Metal measurements

Apple M1 Max. Each process executes three paths. First, it reads back the complete output, then performs warm-up for 6 rounds, followed by balanced rotation for 24 rounds. With 6 processes, 4 groups of links, and 3 resolutions, there are a total of 5,184 hot paths for timing. The table below shows the median time spent on each Pass of the GPU, in microseconds. The reduction is based on the median value of `1 − fused / plan-only` for the same round.

| Scene | Size | Original order | Just plan it | Fusion enabled | It’s just about planning in a relative sense |
|---|---|---:|---:|---:|---:|
| gain, curve, coloring | 1920×1080 | 362.50 | 367.06 | 163.92 | 54.83% |
| gain, curve, coloring | 3840×2160 | 1489.96 | 1499.13 | 443.10 | 70.30% |
| Six-layer mixed with enhanced strength | 1920×1080 | 799.60 | 813.31 | 272.40 | 66.01% |
| Six-layer mixed with enhanced strength | 3840×2160 | 5263.81 | 5257.65 | 873.48 | 83.37% |
| The seventh layer includes ambiguity | 1920×1080 | 782.29 | 787.96 | 623.08 | 20.22% |
| The seventh layer includes ambiguity | 3840×2160 | 6376.27 | 6402.52 | 2195.92 | 65.41% |
| Branch diagrams in the non-fusion stage | 3840×2160 | 6294.19 | 2904.35 | 2917.62 | −0.29% |

In the 6-layer 4K case, the number of attachments has decreased from two to one, and the initial logical allocation has reduced by 63.28 MiB. The image readback covers 72 groups, and the output order, planning, and fusion are consistent across channels. There was no stable additional acceleration during the non-fusion phase. The benchmark uses synthetic input and real Effects::render, with synchronous compilation for each path. The system-driven cache has not been cleared. The results do not represent the entire game frame time. Background switching, parameter changes, and invalid shaders have additional regressions.

```sh
bazel test --config=fast-ui --define=xrg_live=true \
  --test_env=XRACK_XRG_EFFECTS=fuse --test_env=XRACK_XRG_COMPILE=async \
  //mlir/xrg:plan_test //crates/xrack-renderer-wgpu:xrg_renderer_test
out="$(mktemp -d)"
bin="$(bazel info --config=fast-ui --define=xrg_live=true bazel-bin)/crates/xrack-renderer-wgpu/xrg_renderer_test"
XRACK_XRG_DUMP=1 "$bin" --nocapture --test-threads=1 custom_effect::graph::tests::fusion
for n in 0 1 2 3 4 5; do
  XRACK_EFFECT_ROUND="$n" "$bin" --ignored --nocapture benchmark_point_fusion > "$out/run-$n.log"
done
```

For details on the complete fixture and assertions, see [Fusion regression and performance comparison](../../crates/xrack-renderer-wgpu/src/scene3d/custom_effect/graph/tests/fusion/mod.rs).

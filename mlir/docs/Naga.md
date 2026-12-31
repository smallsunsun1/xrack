# Lowering XRS to Naga IR

The desktop renderer accepts authored WGSL and structured Naga modules. XRS transforms compatible shader regions through MLIR. The portable path submits validated modules through `wgpu::ShaderSource::Naga`. The [native queue and built-in compute paths](FrameGraph.md#compiler-and-device-responsibilities) also consume Naga IR.

## Where lowering stops

XRG describes a graph of work. The dependencies of a Bloom pass tell the scheduler where the pass may execute and when its inputs can be reused. They leave the sample coordinates, filter weights, workgroup barriers and stores to the shader. XRS can specialize such a computation and the Naga builder can link it with the rest of a WGSL module. Keeping that module preserves the authored entry points, resource types and binding information used by wgpu.

MLIR can [lower GPU operations to SPIR-V](https://mlir.llvm.org/docs/Passes/#convert-gpu-to-spirv) and [serialize a SPIR-V module](https://mlir.llvm.org/docs/Dialects/SPIR-V/#serialization-and-deserialization). A direct Vulkan backend would first need a complete kernel, including its resource interface and target capabilities. For example, a self-contained tiled Bloom reduction could be compared with the current implementation using identical inputs, compiled layouts, warm-up and GPU timestamps. Such a path would still need independent support for authored shader composition and other graphics APIs. XRack uses the released Naga backend today.

[Window optimization](Window.md) supports the import of bounded double-loop structures from Naga. It utilizes MLIR for expansion, edge processing, and local updates, and then writes the optimized regions back into the original Naga module.

[Cross-Shader Fusion](EffectFusion.md) supports combining multiple independent handwritten `scene_effect` functions into a single entry point, and exporting the source code using `xrs-shader --kind effects`.

## Choose a path

| Build and runtime configuration | Operation |
| --- | --- |
| Default desktop Bazel build | Live XRG and XRS, including material linking and tone mapping. GPU selection runs where supported. |
| Standalone Cargo dependency | Portable policies and the standard Rust shader dependencies. Selecting `Auto` does not link a live MLIR compiler. |
| `XRACK_XRG=mlir-auto` or `mlir-aligned` | Execute compiler-generated GI programs with packed or aligned RGB storage |
| `XRACK_XRG=live-mlir` | Explicitly request live GI graph and shader generation |
| `--config=render-aot` | Use packaged MLIR schedules and shader programs without an in-process compiler |

```sh
# Isolate the material and tone mapping transforms for comparison.
export XRACK_XRG_MATERIAL=off
export XRACK_XRG_POST=off
export XRACK_XRG_BLOOM=profile
```

In Bloom, the `split` or `tile` can be used to fix the calculation path. `auto` and `profile` are determined based on the [Runtime selection strategy](AdaptiveRendering.md), which selects the handwritten element or Naga for calculation. If effects are not enabled, the device does not meet the requirements, or a recoverable compilation error occurs, the handwritten path will be retained. If a runtime GI compilation is explicitly requested but the compiler is missing, an error will be reported.

The device cache retains generated modules for the built-in mesh, compact mesh, shadow receiver and tone mapping programs. It distinguishes the material link mode and receiver layout. Tone maps also distinguish the selected curve. A custom grade bypasses the built-in key, and material programs with authored WGSL keep their full source and binding identity.

## Compiler responsibilities

1. [TableGen definition](../include/xrack/Dialect/XRS/IR/XRS.td) generates an operation constructor of the specified type. Rust declares the structure, and MLIR verifies and executes [Optimizing pipelines](../lib/Pass/RenderPipelines.cc).
2. [Command definition](../include/xrack-c/ShaderIR.h) and [Operation code](../lib/Target/Naga/Instructions.cc) describe the dependencies and immediate numbers of SSA values. [Real-time interface](../lib/Target/Naga/Lower.cc) exports records during the context validity period, while Rust immediately copies them. Offline GI generates entry tables and records in the same format within `plans.rs`. The final application does not need to link with the native MLIR. The offline and real-time modes compare the opcode and operands item by item for testing purposes.
3. [Naga constructor](../bindings/rust/graph/naga_ir/builder.rs) handles the evaluation of expressions, local values, function calls, and structured control flows. After validation, the reflection of global variables used at the entry point is bound through the binding process. Handwritten Shader codes are parsed by the WGSL frontend, and selected scalar functions can be imported into MLIR. The dynamic part of the runtime is directly constructed into Naga IR. The final device validation is performed by wgpu.

| Subgraph | Implementation |
| --- | --- |
| [PBR](../bindings/rust/graph/naga_ir/mod.rs) | Fresnel and GGX have been reduced to `func.func`, `arith`, `math`, and `func.return`. In the parsed mesh modules, the function bodies are replaced by their names and signatures, while the original handle and call relationships remain unchanged. |
| [Tone mapping](../bindings/rust/graph/naga_ir/pixel.rs) | Calculate the required operations in reverse from the boundary of each retained image, construct tile entry points, and retain the host vertex entry points. Offset sampling has explicit edge clamping. |
| [Bloom](../bindings/rust/graph/naga_ir/tile.rs) | Construct a phased entry based on the workgroup, shared windows, and sampling offset. [workgroup Pass](Workgroup.md) generates a standard MLIR loop, memory access, and synchronization for the fusion entry, and then Rust accesses the structured command to generate Naga. |
| [GI](../bindings/rust/graph/naga_ir/probe.rs) | The 15 compute entry points share lighting and material lookup functions. Six-neighbor diffusion preserves the accumulation order. All lanes, including those outside the valid region, participate in shared-memory barriers. History writes stay within the submitted bounds. |

## Verification

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --config=render-mlir \
  --test_env=XRACK_XRG_MATERIAL=mlir --test_env=XRACK_XRG_POST=mlir \
  --test_env=XRACK_XRG_BLOOM=profile \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:texture_budget_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test
bazel test --config=fast-ui //tests:scene3d_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test
```

Use `xrg-opt --shader-ir-raw` and `xrg-opt --shader-ir` to compare the MLIR before and after GI optimization. `xrg-opt --emit` outputs the Rust data table during the build process. Set `XRACK_XRG_DUMP=1` to check the IR of real-time GI. If you need to view the results of material, tone mapping, and block generation, point `XRACK_MATERIAL_DUMP`, `XRACK_PIXEL_DUMP`, and `XRACK_TILE_DUMP` to the existing directories, and run the corresponding GPU tests or benchmarks as needed. The `dump_naga_msl` on macOS can be used in conjunction with `XRACK_NAGA_DUMP` to export Naga's Metal diagnostic source code.

The numerical comparisons are based on direct rendering. The hardware tests cover 65,536 groups of inputs for both Fresnel and GGX, 8 combinations of displays, 50 types of texture maps for resource reflection, and two types of GI storage layouts. There may be differences in the last digits between half-precision texture filtering and floating-point contraction on different hardware platforms.

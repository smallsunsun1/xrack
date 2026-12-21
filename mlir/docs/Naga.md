# Lowering XRS to Naga IR

The standard renderer organizes draw calls in Rust and uses handwritten WGSL. The experimental renderer generates structured Naga IR for XRS shaders and submits it through `wgpu::ShaderSource::Naga`. [Handwritten WGSL and offline export](Authoring.md) uses the Naga frontend and writer. The runtime consumes Naga modules directly. See [Workgroup compilation and optimization](Workgroup.md) for tiled fusion.

[Window optimization](Window.md) supports the import of bounded double-loop structures from Naga. It utilizes MLIR for expansion, edge processing, and local updates, and then writes the optimized regions back into the original Naga module.

[Cross-Shader Fusion](EffectFusion.md) supports combining multiple independent handwritten `scene_effect` functions into a single entry point, and exporting the source code using `xrs-shader --kind effects`.

## Choose a path

| Build and runtime configuration | Operation |
| --- | --- |
| `//crates/xrack-renderer-wgpu:xrack_renderer_wgpu` | Default direct rendering, retaining handwritten shaders and original device cache |
| `xrg_renderer`, `XRACK_XRG=mlir-auto`, or `mlir-aligned` | Run MLIR at build time, the program loads structured instructions, using 12-byte and 16-byte RGB for storage |
| `xrg_renderer` and `XRACK_XRG=live-rust` | Rust schedules the render graph at runtime, and GI uses XRS commands that are optimized at build time |
| Additionally specify `--define=xrg_live=true` and `XRACK_XRG=live-mlir` | Build the graph, optimize it and generate the Naga GI module in process |
| Also specify `--define=xrg_live=true` and the following effect settings | Enable the material, per-pixel postprocessing, and Bloom separately, and they can be combined independently |

```sh
export XRACK_XRG_MATERIAL=mlir
export XRACK_XRG_POST=mlir
export XRACK_XRG_BLOOM=profile
```

In Bloom, the `split` or `tile` can be used to fix the calculation path. `auto` and `profile` are determined based on the [Runtime selection strategy](AdaptiveRendering.md), which selects the handwritten element or Naga for calculation. If effects are not enabled, the device does not meet the requirements, or a recoverable compilation error occurs, the handwritten path will be retained. If a runtime GI compilation is explicitly requested but the compiler is missing, an error will be reported.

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
bazel test --config=fast-ui --define=xrg_live=true \
  --test_env=XRACK_XRG_MATERIAL=mlir --test_env=XRACK_XRG_POST=mlir \
  --test_env=XRACK_XRG_BLOOM=profile \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test
bazel test --config=fast-ui //tests:scene3d_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test
```

Use `xrg-opt --shader-ir-raw` and `xrg-opt --shader-ir` to compare the MLIR before and after GI optimization. `xrg-opt --emit` outputs the Rust data table during the build process. Set `XRACK_XRG_DUMP=1` to check the IR of real-time GI. If you need to view the results of material, tone mapping, and block generation, point `XRACK_MATERIAL_DUMP`, `XRACK_PIXEL_DUMP`, and `XRACK_TILE_DUMP` to the existing directories, and run the corresponding GPU tests or benchmarks as needed. The `dump_naga_msl` on macOS can be used in conjunction with `XRACK_NAGA_DUMP` to export Naga's Metal diagnostic source code.

The numerical comparisons are based on direct rendering. The hardware tests cover 65,536 groups of inputs for both Fresnel and GGX, 8 combinations of displays, 50 types of texture maps for resource reflection, and two types of GI storage layouts. There may be differences in the last digits between half-precision texture filtering and floating-point contraction on different hardware platforms.

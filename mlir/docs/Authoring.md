# Import WGSL, optimize MLIR and export shader source

Humans or code assistants can directly submit WGSL. The default renderer retains the original handwritten paths. For real-time experimental rendering, Naga IR can be directly submitted. Offline tools can export the final module as an editable WGSL.

[Cross-Shader Fusion](EffectFusion.md) supports combining multiple independent handwritten `scene_effect` functions into a single entry point, and exporting the source code using `xrs-shader --kind effects`. `--engine compute` or `--engine raster` can be used to export independent calculation or entry points for [Integer neighborhood sampling](Neighborhood.md#export-and-rerun).

## Write a postprocessing function

[Example](../examples/grade.wgsl) adds a curve to the red channel, and slightly lowers the blue channel. This curve applies to the colors that are received by the color correction entry and before the output encoding. It retains the input alpha value.

```wgsl
fn warm_curve(x: f32) -> f32 {
    let c = max(x, 0.0);
    return min(1.0, c + 0.12 * (c * c) / (1.0 + c * c));
}

fn xrs_grade(color: vec4f) -> vec4f {
    if color.a == 0.0 {
        return color;
    }
    return vec4f(warm_curve(color.r), color.g, color.b * 0.92, color.a);
}
```

When building an experimental application that depends on `//crates/xrack-renderer-wgpu:xrg_renderer`, pass in `--define=xrg_live=true`. Configure the path before starting the application.

```sh
export XRACK_XRG_POST=mlir
export XRACK_XRG_GRADE="$PWD/mlir/examples/grade.wgsl"
export XRACK_XRG_FUNCTIONS=warm_curve
```

- When `XRACK_XRG_FUNCTIONS` is omitted, the entire handwritten color library is used directly. When function names are specified with commas, these functions are imported into XRS for optimization. In the example, `c * c` is combined into one operation through two multiplications. `xrs_grade`, which contains branches, continues to use the function bodies provided by Naga’s frontend.
- [Renderer](../../crates/xrack-renderer-wgpu/src/scene3d/postprocess.rs) reads the file on first use and caches the validated library and effect combinations in the process. Restart after editing the file or changing the settings. Hot reload is unavailable. Use only trusted local shaders.
- The color mapping file must be verifiable independently, and `fn xrs_grade(color: vec4f) -> vec4f` should be provided. Local variables, branches, and ordinary function calls are allowed. The addition of global variables, entry points, overrides, device extensions, derivatives, and discard is prohibited. The handwritten library and the host WGSL are parsed together at the frontend. Their names should not conflict. XRS can be expressed using one `xrs.grade` command, and after fusion, it still constitutes one drawing operation.
- When the import fails, the renderer records the diagnosis and switches to using a complete hand-written color library. If the file itself is invalid, the custom color adjustment is disabled. The command line strictly checks the specified functions, and exits and provides a diagnosis if it fails.
- The material can be set to `XRACK_XRG_MATERIAL=import`, and Fresnel, GGX, and `sheen_scattering` when it exists can be imported directly from the mesh in WGSL. `mlir` continues to use Rust's typed declarations. Both methods retain other handwritten functions.

## Round-trip an edited shader

Use `--kind effects --emit feature` to export [an offline effect package](ImageGraph.md#offline-effect-packages). The compiler handles long chains, point transforms and bounded neighborhoods. Pass `--engine raster` or `--engine compute` to select the execution path. Each package also contains the original shaders for sequential execution.

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui --config=xrs-wgsl //mlir/xrg:xrs-shader
tool="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/mlir/xrg/xrs-shader"
shader=crates/xrack-renderer-wgpu/src/scene3d
out="$(mktemp -d)"

"$tool" -i mlir/examples/grade.wgsl -f warm_curve --emit before > "$out/before.mlir"
"$tool" -i mlir/examples/grade.wgsl -f warm_curve --emit after > "$out/after.mlir"
"$tool" -i mlir/examples/grade.wgsl -f warm_curve > "$out/grade.wgsl"
"$tool" -i "$out/grade.wgsl" -f warm_curve --emit after > "$out/reimport.mlir"

"$tool" --kind display --mode 7 -i "$shader/display_color.wgsl" \
    -i "$shader/tone_map.wgsl" --grade "$out/grade.wgsl" -f warm_curve > "$out/display.wgsl"
"$tool" --kind bloom -i "$shader/bloom.wgsl" --high > "$out/bloom.wgsl"
```

`--kind library` is the default mode of [Command line](../tools/xrs-shader/main.rs). Pass a complete WGSL module to retain its entry points and optimize only the selected function. Use `--emit naga` to inspect handwritten source alone. The effect bits in display mode correspond to bloom, LUT and lens flare, in that order. During a combined export, `before` prints the selected scalar functions as MLIR and `after` prints the pixel pipeline.

The runtime color adjustment interface receives an independent `grade.wgsl`. It includes device binding and the complete `display.wgsl`, `bloom.wgsl` entry, which can be used for debugging or loaded separately as a wgpu shader. Naga Writer will standardize identifiers, layout, and constants, with comments not being retained. During export, the source code is re-parse, and the entry stage, workgroup size, and binding usage are checked. Name changes are written to the standard error, for example, `xrs_pixel_0` becomes `xrs_pixel_0_`. When creating a pipeline using the exported file, the name after export should be used, along with the corresponding override values.

## Import nested sampling loops

`--kind window` allows for the direct import of supported features such as double-layer loops, local states, buffer read/write operations, and conditional branches from the WGSL calculation interface. The `--entry` option provides radius hints, while `--radius` offers radius suggestions. `--strategy` determines the optimal combination of these features. For detailed semantics, usage examples, limitations, and performance comparisons, please refer to [SSAO window optimization](Window.md).

## Supported scalar functions

[WGSL Importer](../bindings/rust/graph/naga_ir/authored.rs) selects a function from the verified Naga modules. The Builder generated by TableGen is used to construct XRS. Each function has its own signature and scope. [Reduce and export](../lib/Target/Naga/Lower.cc) uses standard `func`, `arith`, and `math` to perform common expression elimination. Finally, the Naga function bodies are replaced with the original handlers and signatures, while maintaining the caller and resource layout.

A single operation can explicitly select 1 to 256 functions. Each function can have up to 32 f32 parameters, and the return value is also of type f32. Supports include finite constants, arithmetic operations such as addition, subtraction, multiplication, and division, negation, abs, min, max, pow, sqrt, as well as immutable local expressions. Texture operations, control flows, function calls, variable states, and vector calculations can remain in the WGSL functions that are not selected.

`--config=xrs-wgsl` only enables the use of Naga 30.0.1 for `wgsl_out` and export interfaces in offline builds. When upgrading Naga or modifying the external repository name, it is necessary to check the per-crate matching path of [.bazelrc](../../.bazelrc). Real-time applications do not require this configuration.

## Verify the result

```sh
bazel test --config=fast-ui --config=xrs-wgsl --test_output=errors \
  --test_env=XRACK_XRG_POST=mlir --test_env=XRACK_XRG_MATERIAL=import \
  --test_env=XRACK_XRG_COMPILE=async --test_env=XRACK_XRG_BLOOM=tune \
  //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test \
  //crates/xrack-renderer-wgpu:xrs_pixels_test \
  //crates/xrack-renderer-wgpu:xrs_shader_test \
  //crates/xrack-renderer-wgpu:xrs_gpu_test
```

On Apple M1 Max with Metal, 3 output formats and 2 alpha settings produced 6 cases at 97×53. Comparing handwritten color grading, imported scalar functions and re-exported WGSL with a separate fragment reference yielded no channel differences across 18 GPU readbacks. Fresnel and GGX also matched the original functions bit for bit for 65,536 inputs each. These observations apply to the stated device and inputs.

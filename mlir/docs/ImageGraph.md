# Planning multi-pass images with XRG

XRG plans Scene3D image dependencies, redundant work, draw order and temporary textures. [Cross-shader fusion](EffectFusion.md) can eliminate intermediate textures, including those between separately registered features.

## Application builds

Select a configuration on the application target. The application, XRack and the window host use the same renderer crate and registration table.

| Bazel build | Runtime |
|---|---|
| Default | Native Rust scheduling and ordinary WGSL. Cargo retains this path. |
| `--config=render-aot` | Build-time MLIR generation of resident-world GI schedules and XRS probe kernels. The application uses the packed tables without linking a live MLIR compiler. Runtime-authored WGSL still uses the ordinary renderer. |
| `--config=render-mlir` | Live XRG and XRS, including registered image graphs, native plugin scheduling and the forward view planner. |

For example, build the public crate with `bazel build --config=render-mlir //crates/xrack:xrack`. Use the same flag with your application's `bazel run` command. The separate `xrg_renderer` target remains available to compiler tests. Its `--define=xrg_live=true` switch alone does not select the application renderer.

Set `XRACK_RENDER_OPTIMIZER` before creating a renderer or registering plugins. `native` selects the reference schedule, `auto` is the default, `mlir` requests compilation for supported workloads, and `profile` enables the existing adaptive selectors for forward views, effects, bloom and AO. The latter two require a live build for runtime compilation. Per-stage switches take precedence except in native mode. Missing GPU timings leave the static choice in place. Check `RenderOptimizer::configured()`, `live_available()` and `offline_plans_available()` separately.

## Register a RenderFeature from Rust

A [RenderFeature](../../crates/xrack-renderer-wgpu/src/render_feature.rs) selects a native rendering group or describes a primary viewport's frame-local image passes. Register once on the UI thread and keep the returned handle alive. Rust AOT and interpreted views use the same registry.

### Native rendering groups

```rust
use xrack::renderer::{
    RenderFeature, SceneExtensionRegistration, gpu_world::TrianglePath, register_render_feature,
};

fn install_lighting() -> Result<Vec<SceneExtensionRegistration>, String> {
    [
        ("app/shadows", RenderFeature::shadows(true)),
        ("app/ao", RenderFeature::ambient_occlusion(true)),
        ("app/gi", RenderFeature::global_illumination(true)),
        ("app/geometry", RenderFeature::geometry_group(TrianglePath::Auto, true)),
    ]
    .into_iter()
    .map(|(name, feature)| register_render_feature(name, feature))
    .collect()
}
```

```xr
SceneView3D {
    render-extensions <- ["app/geometry", "app/shadows", "app/ao", "app/gi"];
    ssgi-occlusion <- 0.0;
    ssgi-simulated-bounce-enabled <- true;
}
```

The renderer resolves native groups once before visibility and attachment selection. Each distinct name is used once. The last distinct name for a group overrides its viewport switch. Removing the registration restores the authored setting on the next draw. Per-light controls, material eligibility and quality parameters still apply. Named captures retain their own settings.

| Constructor | Scope |
|---|---|
| `shadows(bool)` | Native shadow maps, including eligible world casters. |
| `ambient_occlusion(bool)` | Depth, ambient occlusion and optional softening. Clean cached results are imported. |
| `global_illumination(bool)` | Screen-space indirect trace, denoise, optional simulated bounce and composite. Positive SSGI occlusion replaces the separate AO pass. Use zero as above to keep standalone AO. World light volumes and ray tracing keep their own controls. |
| `geometry_group(path, depth_prepass)` | Per-view triangle selection and scene depth prepass. `Auto` uses mesh thresholds, `Hybrid` requests GPU classification, prefix scan and index emission on eligible imported meshes, and `Hardware` leaves selection to rasterization. Explicit material prepasses remain in effect. |
| `voxel_gi(bool)` | Switch indirect lighting for registered GPU worlds. An independent world skips propagation while disabled and refreshes all levels on resume. Linked participants continue contributing to shared volumes. Occupancy and direct lighting remain active. |
| `ray_tracing(bool)` | Override the view's ray request. Device capabilities, the configured backend and the global off switch still apply. |
| `volumetric_fog(bool)` | Include or exclude authored volumes and scattering during forward shading. |
| `bloom(bool)` | Override bloom using the view's existing threshold, quality and level settings. |
| `temporal_reconstruction(RenderQuality)` | Set the reconstruction preset for this view. Native disables it and Auto follows the existing controller. Eligible views of at least 1280 × 720 each retain independent color, depth, motion and jitter history. |

The [forward graph](../../crates/xrack-core/src/forward_view.rs) uses the effective passes after eligibility and cache checks. In an XRG live build, eligible registered groups automatically request MLIR scheduling when `XRACK_XRG_VIEW` and `XRACK_XRG` are unset. Set `XRACK_XRG_VIEW=rust` to compare with the native scheduler. A rejected plan falls back to Rust. Native groups have no fixed image pass count.

### Image graphs

```rust
use xrack::renderer::{
    RenderFeature, RenderFeaturePass, SceneExtensionRegistration, register_render_feature,
};

fn install_grade() -> Result<SceneExtensionRegistration, String> {
    let tint = r#"
        fn scene_effect(uv: vec2f) -> vec4f {
            let color = scene_color(uv);
            return vec4f(color.rgb * scene_effect_parameters(), color.a);
        }
    "#;
    let graph = RenderFeature::new("graded", [
        RenderFeaturePass::new("warm", tint).parameters([1.1, 1.0, 0.9]),
        RenderFeaturePass::new("graded", tint).input("warm").parameters([0.9, 0.9, 0.9]),
    ])?;
    register_render_feature("app/grade", graph)
}
```

```xr
SceneView3D {
    render-extensions <- ["app/grade"];
}
```

The first argument to `RenderFeature::new` selects the output. Passes may be declared in any order. Omit `input` to sample the incoming color or name another pass to sample its output. Each `buffer(name)` adds an input for `scene_buffer_color(slot, uv)`, in slot order. `scale` sets the pass resolution relative to the viewport. Use `with_depth()` for `scene_depth(uv)`. The builder validates WGSL and rejects duplicate outputs, cycles and missing dependencies, then prunes unreachable passes.

Native callbacks keep their original stages. Registered graphs run once per name in list order after temporal resolve and before authored `scene-effects` and bloom. Each graph receives the previous graph's color with its own local names. The renderer rebases local producers and buffer slots for adjacent compatible full-resolution graphs. Depth, camera, custom vertices, a change of grid and explicit original-image reads preserve separate graphs. The compiler verifies each potential fusion. Named captures and views with internal passes disabled skip these graphs. Use authored effects for clocks, custom uniforms or material surface data.

Call `with_history()` on a pass to append its last submitted output to the sampled buffer list. For a pass with no other buffers, test `scene_has_buffer(0u)` before reading `scene_buffer_color(0u, uv)`. History is scoped by viewport and registration revision. A missing pass or a new registration starts cold. Temporal passes block cross-graph fusion and viewport cache reuse.

Use `RenderFeature::compose(&[first, second])?` to explicitly combine compatible full-resolution color graphs, including the original stages of offline packages. This creates one graph for live compilation. Use independent registrations to preserve precompiled ranges. `feature.with_parameters(&values)?` returns a new feature with the same shader sources. Values follow the execution order of live passes.

The regular renderer runs the pruned graph directly. In an XRG renderer built with `--define=xrg_live=true`, leaving `XRACK_XRG_EFFECTS` unset automatically selects MLIR planning and device-aware XRS fusion for eligible registered graphs. The optimizer can reuse intermediate storage, fold equivalent passes and fuse compatible shaders. A depth read, an unavailable compiler plan or an unsupported graph retains sequential execution. The optimization does not reorder arbitrary native callbacks. Set `XRACK_XRG_EFFECTS=off` for a sequential comparison or `XRACK_XRG_DUMP=1` to inspect compilation. Subtract successive `scene_draw_stats().custom_effect_passes` values to measure executed passes on a redrawn view.

<a id="offline-point-effect-packages"></a>

## Offline effect packages

Use [the XRS compiler](Authoring.md) on a build machine to package one or more full-resolution WGSL color effects. The default renderer can load the resulting UTF-8 file without runtime MLIR. The loader requires `xrack.effects.v2` with the input shaders in order and a list of non-overlapping optimized ranges. Each range declares a unit-strength guard and sampling offsets. Rebuild older files with the current compiler. GPU pipelines are still created on the target device.

```sh
bazel build --config=xrs-wgsl //mlir/xrg:xrs-shader
tool="$(bazel info --config=xrs-wgsl bazel-bin)/mlir/xrg/xrs-shader"
"$tool" --kind effects --emit feature \
    -i mlir/examples/effects/gain.wgsl \
    -i mlir/examples/effects/curve.wgsl \
    -i mlir/examples/effects/tint.wgsl > grade.xrfx
```

Package the file with the application. For Rust `include_str!` in a Bazel target, include the file in `compile_data`. Supply one parameter vector per source shader, including stages with no parameters.

```rust
use xrack::renderer::{RenderFeature, SceneExtensionRegistration, register_render_feature};

fn install_grade() -> Result<SceneExtensionRegistration, String> {
    let grade = RenderFeature::from_compiled_effects(
        include_str!("grade.xrfx"),
        &[[1.25, 0., 0.], [0.; 3], [1., 0.25, 0.5]],
    )?;
    register_render_feature("app/grade", grade)
}
```

### Neighborhoods and long chains

This example specializes the two passes of the puzzle blur to horizontal and vertical texel offsets. The gain and tint still use the runtime values in their parameter vectors.

```sh
"$tool" --kind effects --emit feature --engine compute \
    -i mlir/examples/effects/gain.wgsl --offset 0,0 \
    -i examples/puzzle3d/effects/blur.wgsl --offset 1,0 \
    -i examples/puzzle3d/effects/blur.wgsl --offset 0,1 \
    -i mlir/examples/effects/tint.wgsl --offset 0,0 > blur.xrfx
```

```rust
let blur = RenderFeature::from_compiled_effects(
    include_str!("blur.xrfx"),
    &[[1.25, 0., 0.], [1., 0., 0.], [0., 1., 0.], [1., 0.25, 0.5]],
)?;
```

The offline compiler and live planner share a cost model for linear chains. It scores potential cuts using expression counts, repeated sampling and the cost of storing an intermediate. A program can cover up to 32 stages. Longer chains use multiple programs. With no explicit engine the compiler can emit a fragment program, a tiled compute program and a more compact compute program for one spatial range. The compact program must pass the same XRS proof with at most 128 lanes and use less shared memory. Existing packages still load. Use `--engine raster` or `--engine compute` to force a single variant.

The renderer checks device limits before choosing a candidate. It starts with the device cost model, keeps drawing with the current program while alternatives compile in the background on native hosts, and uses [GPU feedback](FrameGraph.md#gpu-feedback-for-offline-packages) to compare eligible variants. Native plugins can join the [same measurement schedule](FrameGraph.md#shared-specialization) through `specialization::Family`. If the chosen pipeline is rejected the renderer tries the remaining variants, then the original shaders. Offline package execution and timestamp feedback do not require runtime MLIR.

The sampling proof accepts integer offsets up to eight texels along each axis and at most 25 distinct taps per effect. A tile can have up to eight spatial windows. For offsets derived from `scene_effect_parameters().xy`, supply one `--offset` per input. Missing or fractional offsets leave the affected stage standalone. When runtime XY differs from a proven offset, that range uses the original shaders. If no optimized range matches and live MLIR is enabled, the renderer can specialize the original graph for the new footprint. Color parameters remain editable. Other ranges can still fuse.

Use `--metal` for Metal rounding. A target mismatch, unavailable HDR intermediate or `XRACK_RENDER_OPTIMIZER=native` selects the original shaders. Device pipeline rejection affects only that range. A packaged feature keeps its own boundary beside a live graph. Reports show `aot-fused` for one draw, `aot-compute` for one dispatch, `aot-segmented` for a chain containing multiple passes and at least one optimized range, or `offline sequential fallback` for the original stages.

For the gain/curve/tint GPU comparison, set `--test_env=XRACK_TEST_EFFECT_PACKAGE=/absolute/path/to/grade.xrfx` on `//crates/xrack-renderer-wgpu:render_feature_test`. To exercise the compiler and renderer together, also set `--test_env=XRACK_TEST_XRS_SHADER=/absolute/path/to/xrs-shader` to a host executable accessible to the test. The test compares long chains, partial workgroups, blur, mixed ranges and changed offsets against sequential execution.

### Prewarming and reuse

On native hosts call `renderer.prewarm_render_feature(&feature)?` before the first draw to queue up to 64 eligible pipelines. It returns the number queued. `renderer.poll_render_features()` publishes ready batches and returns the number still pending. Drawing also polls. A pending compiled range can draw its original shaders. Pipelines requiring dynamic depth or extra textures still use their normal build path.

Effect uniforms occupy immutable aligned records in three rotating pages. Fullscreen draws use dynamic offsets, and the binding cache matches the input views, pipeline layout and uniform page. Eligible HDR attachments move between the postprocess and effect pools only while unleased.

## Native plugins and private storage

Implement [RenderFeaturePlugin](../../crates/xrack-renderer-wgpu/src/feature_graph.rs) and retain the handle from `register_render_plugin(name, plugin)`. For a declarative plugin, implement only `declare` and call either `graph.feature(existing_feature)` or `graph.images(output, passes)`. The latter uses the same dependency and history checks as `RenderFeature::new`. Select the registered name in `render-extensions`.

This example blends one quarter of the previous output into the current input. The first frame uses the incoming color.

```rust
use xrack::renderer::{
    RenderFeatureGraph, RenderFeaturePass, RenderFeaturePlugin,
    SceneExtensionRegistration, register_render_plugin,
};

struct Trail;

impl RenderFeaturePlugin for Trail {
    fn declare(&self, graph: &mut RenderFeatureGraph) -> Result<(), String> {
        let shader = r#"
            fn scene_effect(uv: vec2f) -> vec4f {
                let current = scene_color(uv);
                if !scene_has_buffer(0u) { return current; }
                return mix(current, scene_buffer_color(0u, uv), 0.25);
            }
        "#;
        graph.images("trail", [RenderFeaturePass::new("trail", shader).with_history()])
    }
}

fn install() -> Result<SceneExtensionRegistration, String> {
    register_render_plugin("app/trail", Trail)
}
```

Plugins that record their own commands declare storage and native tasks instead. A physical slot used exclusively during preparation can be shared across sequential plugins on one renderer. A slot still needed during color rendering stays private. Record writes on the supplied encoder and keep buffer handles scoped to their tasks.

```rust
fn declare(&self, graph: &mut RenderFeatureGraph) -> Result<(), String> {
    graph.scratch_limit(8192);
    graph.storage("visible", 4096)?;
    graph.storage("sorted", 4096)?;
    graph.storage("indices", 4096)?;
    graph.prepare("classify", &[], &["visible"], 4)?;
    graph.prepare("sort", &["visible"], &["sorted"], 2)?;
    graph.prepare("emit", &["sorted"], &["indices"], 1)?;
    graph.color("overlay", &["indices"], true)
}
```

Implement `prepare` to record the named producers with the provided encoder. Implement `execute` to record each color consumer after built-in transparency. The last argument to `color` requests sampled depth. Use `require` to declare device features and `captures` for external read-only attachments. Device incompatibility or a preparation error skips the plugin's color calls for that draw. Avoid irreversible side effects in preparation because unused producers are pruned. Color tasks always retain declaration order.

Access only the buffers declared for the current task through `FeatureResources::buffer`. Each logical output has a single writer. Use encoder copies or compute passes for writes. Do not hold buffer handles across tasks or call queue writes on scratch. The example uses two physical buffers. The final producer can reuse the first buffer after its last read. Storage is zeroed before the producer, scoped to the registration and allocated again on a device change. The scratch limit applies independently of the renderer's frame cache. Unleased image scratch participates in the renderer's frame budget.

## Measure and test

```rust
let (result, mut report) = xrack::renderer::measure_render_features(|| {
    renderer.snapshot(&root, 640, 360, 1.0, &Default::default())
});
let image = result?;
renderer.poll_viewport_gpu_timing();
let pending = report.poll();
```

Each sample records a name, route, CPU recording nanoseconds, optional GPU interval, pass count when available and tracked allocation bytes. CPU time excludes queue completion. GPU measurements reuse timestamp pairs and can arrive later. Poll again after device progress if `pending` is positive. A missing GPU interval remains absent. Fused image groups and volumetric fog sharing forward work cannot be attributed to independent draws. Do not sum overlapping intervals.

Run `bazel test --define=xrg_live=true //crates/xrack-renderer-wgpu:render_feature_test` on a supported GPU. The dedicated regression runs the feature readbacks normally marked ignored, including multi-registration fusion, private scratch reuse, native group overrides, feedback boundaries and cache invalidation.

## Configuration

Use targets that depend on `//crates/xrack-renderer-wgpu:xrg_renderer`, along with `--define=xrg_live=true` for compilation. Authored effect chains keep sequential execution by default. Explicit effect modes apply to both authored chains and registered features.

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
2. `xrg-fuse-images` follows single-use SSA edges through verified pure work. It can fuse two operations separated by an independent branch. Opaque kernels and external writes end a fusion region. A nonadjacent fusion must keep the storage class of any input whose lifetime would extend across the intervening work. The pass preserves fan-out, exports, operand order and the 32-stage limit. The `xrg.previous` map identifies each surviving chain in both Rust and MLIR.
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

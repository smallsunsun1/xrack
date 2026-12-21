# Choosing SSAO workgroups as the workload changes

The same [SSAO Shader](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion.wgsl) will end prematurely in the blank area. Even if the resolution, filter radius, and render graph remain unchanged, the distribution of effective pixels may still change the shape of the workgroup that renders the fastest. The experimental renderer can directly measure the GPU time and adjust the selection accordingly.

## Enable the experiment

Use `--define=xrg_live=true` to construct a target that depends on `//crates/xrack-renderer-wgpu:xrg_renderer`. This can be set before execution

```sh
export XRACK_XRG_AO=tune
export XRACK_XRG_COMPILE=async
export XRACK_XRG_PROFILE_CACHE="$HOME/.cache/xrack/profiles"
export XRACK_XRG_TRACE=1
```

Only the first item is used to enable optimization. The remaining items are used to enable background compilation, disk decision cache, and diagnostics in sequence. The original `predicate` and other [Fixed policy](Window.md)s do not participate in optimization. If not enabled, the handwritten path will be used instead.

## Changes that trigger recompilation

| Changed | Processing |
|---|---|
| The softening parameter changes, while the radius remains constant | Update uniforms only |
| First use of a radius | Compile the window loop once using MLIR, and then cache the Naga module |
| Workgroup change | Reuse the same module, modify the size of the workgroup at the computing entry, and create device pipelines as needed |
| Resolution change | Record the measurement results separately, using existing programs and pipelines |
| Changes in content at the same size | Use GPU timestamp to detect changes in costs. Re-test if necessary |

[Window module](../bindings/rust/graph/naga_ir/window.rs) provides `workgroup_variant`. Only the specialized entries need to be adjusted. Requests that rely on local thread numbers, shared memory, synchronization, or unanalyzed function calls are rejected. The caller must still ensure that different output pixels are independent of each other, and edge threads are protected by size. The original entry of SSAO meets these two conditions. The binding and the original radius, as well as the edge retreat, are retained. The actual dispatch rounds up for both directions according to the selected workgroup.

For [Tuning logic](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion/windows/mod.rs), there are two programs for managing the management radius of device instances: 1 and 2. Each program can establish up to 3 compute pipelines with dimensions of 8×8, 16×4, or 32×4. These three options share the same MLIR optimization combination. Changes in resolution and content do not affect the compilation per frame. Without available GPU timestamps or device restrictions, a fixed 8×8 size cannot be used during comparison. When background compilation is not completed, the pipelines that are ready will be used first. Calls that do not represent an unready instance will not be considered as candidates for timing.

## When to switch variants

- [selector](../bindings/rust/graph/adaptive.rs) saves up to 16 groups of records based on the actual AO buffer size and radius. Each real softening process executes only one scheme. The reuse viewport statistics timestamp is used, and an independent asynchronous readback slot is used when statistics are not enabled.
- Each of the three candidates undergoes a warm-up. There are six rounds of balance rotation. If the median time taken by a candidate is more than 5% lower than the current solution, and it wins at least four rounds, then four new pairs of samples will be tested again. Only if it wins at least three pairs and still has a time advantage of more than 5%, will a switch be considered. If the advantage is between 2% and 5%, then both the initial six rounds and the re-examination of four pairs must result in a win. The advantage in the re-examination must still exceed 2%.
- After stabilization, a random check is performed every 12 sampling calls. If the time taken changes by more than 25% in two consecutive directions, a re-comparison is required. Even faster times may trigger retesting, as the increase in blank areas may affect the relative performance of different workgroups. Even after stabilization, a recalibration is still necessary after approximately 240 sampling calls. Bloom follows the original 60/600 ratio and 5% threshold.
- [Shared cache](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_profile.rs) is categorized by device, driver, backend, limitations, version, source code, optimization strategies, and candidate sizes. AO and Bloom use different files. Only the workgroup and time-based baselines are restored upon hit. The comparison is repeated after approximately 24 sampled calls. The cache does not include GPU executable files. Asynchronous reading and writing do not block the rendering process. If there is a read failure, timeout, verification failure, or invalid candidate, the calibration is rechecked. Concurrent writes are based on the last atomic replacement.

## Measurements on Apple M1 Max

The Metal offscreen test executes the actual `AmbientOcclusion::evaluate`, with input being synthesized AO and depth buffer. The test switches between dense mapping, block holes, aspect ratio, filter radius, and misaligned diagonal outlines. The optimizer does not display scene labels. Each process undergoes ten segments of load, with each segment consisting of 120 iterations. The softening parameters change with each call. The 10 processes result in a total of 12,000 dynamic selections and 60,000 GPU timestamps. In each process, dynamic instances are compiled in two copies of the MLIR program, with a maximum of six GPU pipelines generated.

| Path | Total flexibility of the GPU: cumulative value | Mean GPU time per run | Mean CPU recording time per run |
|---|---:|---:|---:|
| Original WGSL | 3354.49 ms | 279.54 µs | 27.38 µs |
| Fixed size: 8×8 | 1389.94 ms | 115.83 µs | 30.52 µs |
| Fixed size: 16×4 | 1359.52 ms | 113.29 µs | 30.55 µs |
| Fixed: 32×4 | 1412.53 ms | 117.71 µs | 30.56 µs |
| Dynamic selection | 1347.93 ms | 112.33 µs | 32.62 µs |

The cumulative results include warm-up, exploration, review, and switching. The time for dynamically selecting a relatively fixed 8×8 GPU has decreased by 3.02%. The time for the optimal fixed 16×4 configuration has decreased by 0.85%. The latter case is faster in two out of ten instances. The average CPU recording time for the dynamic strategy is approximately 2.07 µs more than that of the fixed 16×4 configuration. The CPU statistics include the first synchronization of pipeline creation and the binding, decision-making, and recording for each call. This does not include test waits, viewport statistics, or GPU execution time. The CPU and GPU can overlap, and the time of the two groups cannot be directly added to calculate the frame rate. The majority of the benefits from the original WGSL come from [MLIR window optimization](Window.md).

For the final 40 calls in each phase, the median paired reduction for the 1920×1080, 3×3 block-hole workload was 18.33% against fixed 8×8. Returning to a dense image was 0.09% slower. The 5×5 block-hole phase was 2.65% faster. These tail samples include actual choices and retests. Some samples may still reflect adaptation. The 10 input sets do not establish results for other scenes or devices. Dynamic selection remains optional.

## Verification

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --config=xrs-wgsl --test_output=errors \
  --test_env=XRACK_XRG_AO=tune --test_env=XRACK_XRG_COMPILE=async \
  //mlir/xrg:plan_test //crates/xrack-renderer-wgpu:xrs_pixels_test \
  //crates/xrack-renderer-wgpu:xrg_renderer_test
bin="$(bazel info --config=fast-ui --config=xrs-wgsl bazel-bin)/crates/xrack-renderer-wgpu"
out="$(mktemp -d)"
"$bin/xrs_pixels_test" --nocapture workgroup_variants_keep_output
"$bin/xrs_pixels_test" --ignored --nocapture benchmark_groups > "$out/groups.log"
for n in 0 1 2 3 4 5 6 7 8 9; do
  XRACK_AO_ROUND="$n" "$bin/xrg_renderer_test" --ignored --nocapture \
    benchmark_dynamic_windows > "$out/sequence-$n.log"
done
for phase in write read; do
  XRACK_TEST_AO_DIR="$out/cache" XRACK_TEST_AO_PHASE="$phase" \
    "$bin/xrg_renderer_test" --nocapture tune_real_windows_and_restore
done
```

[Workgroup Readback Test](../../crates/xrack-renderer-wgpu/xrs_window_test.rs) covers two radii, four sets of inputs including edges, and eight workgroup shapes. The maximum absolute AO error is 2.3842×10⁻⁷, and the depth is consistent with the head. [Dynamic comparison](../../crates/xrack-renderer-wgpu/src/scene3d/occlusion/windows/tests.rs) uses synchronous compilation, with five paths rotating in a balanced order. The time between each submission is to wait and readback one real Pass. The test benchmark deliberately does not load disk decisions, and background compilation and cross-process recovery are covered by separate tests. In cross-process testing, the wait for the cache queue to complete is taken into account. The second process's first call restores 32×4, and only one pipeline is created. Actual asynchronous I/O dispatch may delay the first hit.

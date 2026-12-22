# Compiling and tuning XRS workgroups

## From a filter chain to Naga

The sampling semantics of the existing [Rust filter declaration](../bindings/rust/graph/tiles.rs) and XRS will continue to be used. The new process involves placing the control flow of the fusion entry and the access to intermediate images into MLIR. Independent scheduling, the first external texture sampling, and the highlight function will still be provided by the Naga backend and the host library.

1. [TileFilters](../lib/Dialect/XRS/Transforms/TileFilters.cc) propagates the samples of each layer from the output forward. It calculates the total size of each window, the additional edges that need to be read, and the total size of all shared arrays. It supports up to seven consecutive filters. For the tail stage where there is only a central sample and the step size is 1, the values from the producer are directly passed to the same thread. The rounding of RGBA16Float is retained, eliminating the need for intermediate storage and barriers.
2. [Workgroup](../lib/Dialect/XRS/Transforms/Workgroup.cc) constructs `func.func @xrs_fused`. Threads, workgroups, and output coordinates come from `gpu.thread_id`, `gpu.block_id`, and `gpu.global_id`. The window is filled through `scf.for`. Shared memory is represented using `memref.alloca`, `memref.store`, `memref.load`, and the GPU workgroup address space. `gpu.barrier` is used for synchronization. The output boundary is protected by `scf.if`. Filtering weights are calculated using `vector.broadcast` and `arith` floating-point operations. Each axis checks the edge sampling range to avoid linear addresses that are still allocated but span multiple rows. Only loads at the same position are reused during the same read-only phase.
3. [Exporter](../lib/Target/Naga/Schedule.cc) checks the order of allocation and reading after the standard CSE. It requires that each shared array be covered by a loop, and written using the corresponding induction variables. All threads are allowed to read only after passing through the same workgroup barrier. Rejection conditions include barriers, duplicate writes, unknown operations, or inconsistent total shared memory. This applies to the structured filtering subset of this project.
4. [Schedule.td](../include/xrack/Target/Naga/Schedule.td) describes the operation number, SSA reference, and immediate numbers. [TableGen backend](../tools/rust-op-tblgen/main.cc) generates C++ enumeration and Rust's `Step<V>` reader. [Rust backend](../bindings/rust/graph/naga_ir/schedule.rs) accesses instructions and establishes Naga scope, clearing local values and loop variables after leaving the region. The Naga verification module is followed by reflection binding.

## Intermediate image precision

A fused tile keeps values in shared memory where separate passes would write
and sample an RGBA16Float texture. The [pipeline constants](../bindings/rust/graph/tiles.rs)
control those two conversions independently. Metal applies both conversions.
On Mesa llvmpipe, Vulkan image stores truncate toward zero and the filtered
sample stays in full precision. Other Vulkan devices retain the default
half-float conversion.

For exact 2:1 bloom extraction, the fragment and compute paths both load
four texel centers by integer coordinates before applying the brightness
threshold. Odd image sizes still use normalized coordinates. The pixel
tests compare the first image, the final output and the split passes, with
an exact match required for the blur-only chains.

## Use multi-stage fusion

`naga_ir::tiles` provides an existing two-tier phased approach and fusion interface. `naga_ir::cascade` generates a fusion interface that only writes the final image. It takes into account the parsed Bloom library, thread budget, and shared memory budget. The input texture must be divisible by the cumulative step size, and the output texture size must match the cumulative downsampling factor.

```rust
use xrg_plans::graph::{naga_ir, tiles::Filter::*};

let filters = [Extract, BlurX, BlurY, ReduceHigh];
let program = naga_ir::cascade(&filters, 128, 16_384, &library, true)?;
assert_eq!(program.group, [8, 4]);
assert_eq!(program.shared_bytes, 11_840);
assert_eq!(program.dispatch([68, 36]), Some([3, 3]));
assert_eq!(program.dispatch([67, 35]), None);
```

### Select a fusion range from the render graph

In Rust, use `Op::Filter` to mark a pure filtering task. The input is an imported image or a non-changing version of an image. [FilterChains](../lib/Dialect/XRG/Transforms/FilterChains.cc) scans adjacent tasks after the XRG dispatch and dead task elimination. Function names, task labels, and image names do not participate in the evaluation. Each start point can check up to seven operators. The process stops when another image is read, there are non-filtering tasks, or internal results need to be exported. The first layer allows for an additional write-back, and the last layer is always written back. The output of the graph and the active readers are both counted towards the usage count. Candidates may overlap, and the executor can only select the non-overlapping intervals.

In the exported `ExecutionPlan.filters`, each record includes the starting position, maximum depth, and first-level writeback. Rust uses an independent active consumer statistics verification plan. Only image versions explicitly declared as purely operational are allowed to be fused. `access`s containing variable aliases or read-write order constraints reject `Op::Filter`.

In the actual Bloom pyramid, `XRACK_XRG_BLOOM=tile` combines highlight extraction and double downsampling when the graph allows, the input width and height can be divided by 8, and there is sufficient device budget. The third layer of `mask=4` is only written in the last layer. `mask=5` writes back to both the first and last layers through `naga_ir::cascade_with_output`. If the second layer also participates in reconstruction, only the first two layers are fused. The three-layer fusion still requires the creation of an attachment for subsequent reconstruction. The general seven-stage chain is provided by a separate API. Online comparison covers the first two layers of the fixed coverage pyramid.

### Optional background compilation

Set `XRACK_XRG_COMPILE=async` in the real-time experimental renderer. [Compilation slot](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_compile.rs) caches the graph plan, Naga program, and device Compute pipeline. The same cache can only be used once. Tokio blocking threads are compiled within the MLIR context of the working thread. The results continue to follow the existing fragment rendering process before publication, and are read in the next request after publication. Device caches that have been released will not receive results again. Failures will also be recorded to avoid attempting the same incorrect input every frame.

The background mode covers [Per-pixel special effect chain](EffectFusion.md), [Neighborhood sampling and shared memory blocks](Neighborhood.md), native Bloom prefixes, and [SSAO softening](Window.md). The material and color library are still synchronized during the first load. The compiled output is only reused within the current instance. The cross-process cache in the following section only stores performance-related information. Calls that are not ready in the pipeline will be returned, and are not counted as valid warm-up or GPU read-back failures.

## Workgroup search and cross-process caching

The experimental renderer requires the use of `--define=xrg_live=true`. The default Rust renderer does not include workgroup search or disk cache functionality. You can set the following environment variables before running the program.

```sh
export XRACK_XRG_BLOOM=tune
export XRACK_XRG_TRACE=1
export XRACK_XRG_PROFILE_CACHE="$HOME/.cache/xrack/profiles"
```

- `profile` uses [The original comparison involves three paths](AdaptiveRendering.md). After `tune` wins in the fusion path, then compare the 16×8, 8×8, and 16×12 workgroups. The two comparisons use independent timestamps and decision states. Filtering is not performed repeatedly in the same frame. Size comparison also requires a median advantage of more than 5% and a second review. If device resources are insufficient to cover three candidates, only the path comparison is performed. Static selection is used when timestamp support is lacking.
- Enable [Disk cache](../../crates/xrack-renderer-wgpu/src/scene3d/xrs_profile.rs) only with a cache directory and GPU timestamp support. Files are specific to the device, driver, backend, resource limits, version, host code and tuning mode. Entries distinguish dimensions, effect parameter classes and optimized instruction fingerprints. The cache stores decisions and baseline measurements without GPU binaries. Each file holds at most 16 entries. Ignore files larger than 8 KiB, invalid checksums, invalid durations and unknown strategies.
- The read and write operations in the Tokio blocking tasks are executed, with temporary files being replaced atomically. The rendering thread does not wait for the disk. If the first read is not completed in time, the initial selection is used. If it remains unavailable after three attempts, a re-calibration will be performed. Asynchronous writing is attempted to be preserved, but the last update may be lost if the process exits immediately. When multiple processes write to the same cache file at the same time, only the last update may be retained.
- When it happens, the selected strategy and the time-based baseline will be reused. However, it is still necessary to create pipelines for new devices. The recovered selection is checked after approximately 60 sampled calls, and then re-comparated after approximately 120 calls. After that, the normal cycle will be resumed.

### First-call CPU measurements

On the M1 Max, measure the synchronization and background mode once each with 8 new processes. Swap the order of each process. Input 256×128, three-level Bloom, normal quality, `mask=5`, forced `tile`. First, create a general pipeline and attachments, and warm-up the sheet element rendering. After each submission, wait for the GPU. After successfully using the fusion pipeline for the first time, collect 12 hot calls. The median across processes is shown in the table.

| Path | First CPU Recording | The cumulative time since the first execution of the fusion command | cached CPU recording |
| --- | ---: | ---: | ---: |
| Synchronous | 2.617 ms | 2.618 ms | 2.323 µs |
| Background | 0.125 ms | 4.214 ms | 2.292 µs |

The background path records the original pixels. Each call only requests the next step of compilation that has already been input. After 6 to 7 retries in continuous submissions, the fusion pipeline is used. The cumulative time includes intermediate submissions and waiting times, and cannot be equated with the time taken by the compiler itself. If the Metal driver cache is not cleared, the fluctuation when creating a new pipeline may be significant. Another observation shows that it takes approximately 189 ms from the first request to the completion of the fusion command. This measures the impact of the cold path on the recording thread, but a window display has not been measured.

## Reproduce the results

```sh
export CARGO_BAZEL_ISOLATED=false
bazel test --config=fast-ui --define=xrg_live=true --test_env=XRACK_XRG_BLOOM=tune \
    //mlir/xrg:plan_test //mlir/xrg:builder_types_test \
    //crates/xrack-renderer-wgpu:xrg_renderer_test \
    //crates/xrack-renderer-wgpu:xrs_pixels_test

bin="$(bazel info --config=fast-ui bazel-bin)/crates/xrack-renderer-wgpu"
samples="$(mktemp -d)"
XRACK_TILE_DUMP="$samples" "$bin/xrs_pixels_test" --nocapture cascades_match cascade_preserves
for round in 1 2 3 4; do
    XRACK_TEST_ASYNC_FIRST=1 "$bin/xrg_renderer_test" --nocapture background_bloom
    "$bin/xrg_renderer_test" --nocapture background_bloom
done
XRACK_XRG_COMPILE=async "$bin/xrg_renderer_test" --nocapture adaptive_bloom
for phase in write read; do
    XRACK_TEST_PROFILE_DIR="$samples" XRACK_TEST_PROFILE_PHASE="$phase" \
    XRACK_TEST_TUNE_NATURAL=1 XRACK_XRG_TRACE=1 \
    "$bin/xrg_renderer_test" --nocapture tune_and_restore_workgroups
done
```

The cross-process test uses a fresh directory and waits for background tasks only in the test harness. Leave `XRACK_TEST_TUNE_NATURAL` unset to fix the fusion path and isolate workgroup selection. Set it to let GPU samples determine both path and size. When the winning path needs no tuning, the second run restores it directly.

## Apple M1 Max measurements

In Metal, independent process validation was performed on a 256×128 high-quality Bloom. The median times for the first process in the pixel-by-pixel, stage-by-stage, and fusion methods were 108.71, 71.65, and 42.15 microseconds, respectively. Comparing different sizes, 16×8, 8×8, and 16×12 resulted in times of 42.50, 44.92, and 42.56 microseconds, respectively. The 16×8 size was retained. The 42nd call completed two rounds of selection, resulting in the creation of four Compute pipeline variants. The second process hit the target on the first call, and only the selected variant was created. This test involved collecting samples as quickly as possible after submission, with actual rendering occurring asynchronously.

Another 5 processes are used to measure 3,240 GPU timestamps on two levels using the Bloom method. Each group is warmed-up for 6 rounds first, followed by 36 rounds of balancing and rotation. The following is the median of 180 measurements per group, measured in microseconds.

| Input | Original footage elements | Two times Compute | block fusion |
| --- | ---: | ---: | ---: |
| 1080p, standard resolution | 125.94 | 82.06 | 98.79 |
| 1080p high quality | 129.06 | 101.46 | 101.04 |
| 4K ordinary | 354.46 | 354.29 | 448.29 |
| 4K high quality | 382.17 | 428.17 | 463.56 |

The median time for the first compilation of the two-stage graph is approximately 1.44 milliseconds. The median time for recompilation due to reused context is about 307 microseconds, with the optimization stage taking approximately 168 microseconds. Adding a standard dialect and analysis incurs compilation costs. The measurement only covers the first two stages, without including the entire game frame or rendering process. In seven multi-stage scenarios, the fusion output is byte-for-byte consistent with the results of independent RGBA16Float execution. The conventional two-stage Bloom still has a half-precision difference when dealing with some large-scale inputs.

# Headless GPU validation

Use one runner to check the selected hardware, exercise real rendering paths,
record reference images and compare future builds. A run only writes to a new
output directory. It never opens an application window. Run GPU jobs serially
on a machine with a stable power profile. Disable other rendering and build
workloads before collecting performance baselines.

## Build and inspect

```sh
export CARGO_BAZEL_ISOLATED=false
bazel build --config=fast-ui //benchmarks:gpu_bench //examples/ironwood:frame_bench
bin="$(bazel info bazel-bin)"
"$bin/benchmarks/gpu_bench" --list
XRACK_RAY_TRACING=query XRACK_GPU_REQUIRE=query "$bin/benchmarks/gpu_bench"
```

The first command enumerates adapters without creating a GPU device.
The second requests native inline queries, builds a triangle BLAS and
transformed TLAS, then checks a hit and a miss on the selected device.
An older Apple GPU can pass this probe without dedicated intersection units.

[GpuSelection](../../crates/xrack-renderer-wgpu/src/gpu.rs) is shared by
`RenderDevice::request`, the probe and the benchmarks. Rust hosts can pass
a typed policy to `RenderDevice::request_with_selection` or inspect
`gpu_capabilities()` on a renderer or device. The default keeps the existing
low-power adapter preference. The benchmark prefers high performance.

| Control | Behavior |
| --- | --- |
| `XRACK_GPU_BACKEND` | Filter by `metal`, `vulkan` or `dx12`. `auto` keeps the instance's backend set. |
| `XRACK_GPU_ADAPTER` | Choose a visible zero-based index within the backend or a unique name fragment. Ambiguous and missing adapters fail. |
| `XRACK_GPU_POWER` | `low`, `high` or `none`. An explicit adapter overrides power preference. |
| `XRACK_GPU_REQUIRE` | `any` accepts software devices. `hardware` requires an integrated or discrete GPU. `query` additionally requires enabled Ray Query and GPU hit/miss verification. `dedicated` adds a conservative model check. |
| `XRACK_GPU_REPORT` | Set to 1 for machine-readable Ironwood resource and device data on stderr after a replay. |

The model check recognizes Apple M1 and M2 as lacking dedicated RT units.
It accepts known M3 through M5 family labels or GeForce RTX 20 through
50 series labels with the NVIDIA vendor ID. It rejects unknown devices. It uses adapter metadata and cannot
prove which execution units a driver selected for a dispatch. Use `query`
on a supported GPU family outside the table. Record a vendor profiler trace
before claiming dedicated hardware utilization. The adapter and driver
identity in the report should always match the intended machine.

## Rehearse locally

```sh
python3 -B tools/profiling/gpu_bench.py --bin-dir "$bin" --backend metal \
  --require query --modes off,compute,query,wave --warmup 12 --frames 32 --output /tmp/xrack-baseline
python3 -B tools/profiling/gpu_bench.py --bin-dir "$bin" --backend metal \
  --require query --modes off,compute,query,wave --warmup 12 --frames 32 --output /tmp/xrack-candidate \
  --baseline /tmp/xrack-baseline
```

Open `index.html` for a report. `summary.json` includes the effective device
limits, shader features, active modes, timings and regression decisions.
The runner rejects unexpected fallback, mismatched device identity, missing
samples and blank or truncated images. Each run keeps raw RGBA8 and PNG
frames under the case directories. Keep a reviewed completed directory as
an immutable baseline. The runner never promotes a candidate automatically.

| Scene | Exercise |
| --- | --- |
| `shadow` | Point-light changes and shadow atlas allocation |
| `reflection` | Moving source and screen reflections |
| `indirect` | Indirect lighting in a room with varying ambient light |
| `lod` | Near and far level changes |
| `study` | Static material study with area lighting |
| `layers` | Optional full-frame material study with a moving camera and light |
| `ironwood` | Four-seat combat with animated characters, simulation updates and a 3840×2160 scene |

Use `--scenes shadow,lod` for a short check or `--modes off,compute,auto`
to verify fallback behavior on a software Vulkan runner. Only `auto` accepts
a fallback from native to compute. On a CPU adapter also select `--require any`.
Use `--frames`, `--warmup`, `--rounds`, `--units`, `--stride` and `--scale`
consistently across comparisons. Fixture scale does not affect Ironwood.
The driver captures the last frame in a separate deterministic replay for
Ironwood. These are serial CPU update, encoding and GPU completion times,
not display rates. Logs and images are collected outside the measured interval.

## Moving layered materials and Ray Reconstruction

Select `layers` explicitly to keep older baseline case lists comparable.
It uses the Surface Lab viewport with detailed meshes, sheen, thin film,
anisotropy and clearcoat. The first sphere retains the base finish.
The camera moves through ±16° while the key light sweeps through ±70°.
One cycle spans 360 updates. Size is 960 × 540 times `--scale`.
At scale 4 the scene fills the 3840 × 2160 target. Each timed update
builds the authored scene. Only the viewport is drawn. Image readback
starts after the last measured frame.

Build `//benchmarks:gpu_bench` with `-c opt`. Run the native and
reconstructed cases into separate, new directories. The second command
requires the optional [NGX runtime](../../crates/xrack-renderer-wgpu/native/ngx/README.md)
and a compatible NVIDIA Vulkan device. On Windows, follow the SDK setup,
build with `bazel build -c opt --config=dlss //benchmarks:gpu_bench` and
use `bazel info -c opt --config=dlss bazel-bin` as the binary directory.
Explicit DLSS modes first look for an installation beside the executable,
then check `benchmarks/gpu_bench.dlss/`. If that package contains a stale
copy of the benchmark, the runner stops before creating a GPU device.
Other presets continue to use the ordinary executable.

```sh
python3 -B tools/profiling/gpu_bench.py --bin-dir "$bin" --backend vulkan \
  --require query --scenes layers --scale 4 --modes path-query --stride 1 \
  --upscaler native --warmup 60 --frames 360 --rounds 3 --output layers-native
python3 -B tools/profiling/gpu_bench.py --bin-dir "$bin" --backend vulkan \
  --require query --scenes layers --scale 4 --modes path-query --stride 1 \
  --upscaler dlss-rr --warmup 60 --frames 360 --rounds 3 --output layers-rr
```

`dlss-rr` selects Quality, a 2560 × 1440 input for 4K output. Use
`--stride 1` with a path mode. Each warmup and measured step must record
one path pass and one Ray Reconstruction evaluation. A fallback to regular
DLSS fails the run. The engine filter stays off during reconstruction.
This continuous route has no cuts. All steps after the first must offer
valid history to the upscaler. The reconstruction history count is an
engine-side eligibility check. Individual reconstructed pixels can reject
history. A faster light turn can also invalidate the indirect radiance
cache separately. Only dispatches that run the wavefront program count
toward `wave_frames`. A compact path queue alone leaves `wave` false.

For a moving-light comparison, set `XRACK_DLSS_RR_HIGHLIGHTS=0` on
the process to disable the correction. The report records the setting
and the number of frames where the pass ran. The lamp slows down at
each end of the sweep, so this count can be lower than the number of
frames with valid history. Use the same setting for regression gates.

The report shows both resolutions, P99 completion time and the number of
samples above 1/60 second. It measures serial offscreen throughput with
one GPU wait per frame. Display presentation and frame generation are
outside its scope. Compare revisions using the same preset and route.

## Other machines

On Linux use the same Bazel build and pass `--backend vulkan`. On a Windows
host install a matching DXC runtime on PATH and run the commands in PowerShell.

```powershell
$env:CARGO_BAZEL_ISOLATED = "false"
bazel build --config=fast-ui //benchmarks:gpu_bench //examples/ironwood:frame_bench
$bin = bazel info bazel-bin
& "$bin/benchmarks/gpu_bench.exe" --list
python -B tools/profiling/gpu_bench.py --bin-dir $bin --backend dx12 --require query --modes off,query,wave --output dx12-run
python -B tools/profiling/gpu_bench.py --bin-dir $bin --backend vulkan --require query --modes off,query,wave --output vulkan-run
```

Select `--adapter` if multiple adapters are available. The script selects
the wgpu backend explicitly, pins the chosen adapter across processes, and
checks its identity. These commands still need validation on actual Windows
and Linux systems. A software driver checks integration and fallback only.

## Regression gates

For repeatable image comparisons the runner uses synchronous pipeline creation.
Use `--async-programs` for a separate async-compiler baseline. This switch
only affects benchmark subprocesses. Do not compare these two profiles as
if they were the same workload. Small fixtures explicitly publish a new
property value and verify that fresh color draws and active ray passes ran.
Case boundaries record the number of observed compiler processes. Use
`--require-idle` to reject a sample when a compiler is observed or the
check is unavailable. This check cannot rule out other background activity.

The default limits are starting points. Set them per workload after
collecting repeated measurements on stable hardware.

- P50 or P95 completion time increasing by more than `--time-pct` (20%).
- A tracked resource category increasing by more than `--memory-pct` (10%).
- Mean absolute RGBA8 error above `--mae` (0.5) or more than `--pixel-pct`
  (0.1%) of pixels changing by at least eight levels in any channel.

Use `--quality-only` for an image comparison across OS, driver or GPU changes.
It disables timing and memory gates. A mismatched raster, active backend
mode or workload still fails. Resource figures are sampled engine budgets
and optional allocator totals, with overlapping categories. Do not sum them
or label them physical VRAM. Individual fixtures sample after each draw.
Ironwood reports end-of-run resources and the transient high-water mark.
On devices where allocator totals are unavailable, the raw device report
contains `null`. CPU memory and system-wide unified memory are separate.

All workload errors and gate failures return a nonzero exit code. Preserve
the output for inspection. A timeout invalidates the run. The CPU-only
gate tests are available as `bazel test //tools:gpu_bench_test`.

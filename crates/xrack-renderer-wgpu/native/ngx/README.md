# Optional NVIDIA DLSS Vulkan bridge

This is an experimental Vulkan plug-in for x86-64 Windows and Linux. It
implements Super Resolution (SR) and Ray Reconstruction (RR) through the [NVIDIA DLSS SDK](https://github.com/NVIDIA/DLSS).
NVIDIA binaries and headers are not part of XRack. Read the
[NVIDIA RTX SDK license](https://github.com/NVIDIA/DLSS/blob/9981c6350dc58c0ce21f024fd65e31e851c31689/LICENSE.txt)
before opting in. A local build does not perform the distribution steps.

The [Bazel module](../../../../bazel/dlss.MODULE.bazel) pins the SDK revision.
[Repository and packaging rules](../../../../bazel/dlss/) fetch verified inputs
and stage the runtime. The renderer owns the [Vulkan resources and NGX
dispatch](../../src/scene3d/upscaler/vulkan.rs). The bridge implements the
native calls and manages feature handles.

## Optional Bazel bundle on Windows x86-64

Normal builds have no dependency on the NGX SDK. For an authorized build,
supply a stable, unique application GUID. Use the same GUID on developer
machines and CI. Generate it only once for a new project. See the
[NGX project ID API](https://github.com/NVIDIA/DLSS/blob/9981c6350dc58c0ce21f024fd65e31e851c31689/include/nvsdk_ngx_vk.h).

```powershell
# Use the project's existing ID. For a new project, generate one with New-Guid.
$env:NGX_PROJECT_ID = (Get-Content -Raw C:\my-game\ngx-project-id.txt).Trim()
bazel build --config=dlss --compilation_mode=opt //examples/ironwood:play
$bin = (bazel info bazel-bin)
$env:XRACK_GPU_BACKEND = "vulkan"
$env:XRACK_UPSCALER = "dlss"
$env:XRACK_GPU_CAPABILITIES = "1"
& "$bin\examples\ironwood\play.dlss\play.exe"
```

The config applies a packaging aspect to each requested `rust_binary`.
It writes a separate `<target>.dlss/` directory containing the executable,
DLL runfiles, `xrack_ngx.dll`, `nvngx_dlss.dll`, `nvngx_dlssd.dll` and NVIDIA's
license. The aspect stages declared native `.xra` runfiles under `content/`
and copies the optional `.xrassets` inventory beside the executable. Each
archive has its own copy action. Keep the game's audio files, movies and
other runtime dependencies together with this directory. Run the staged copy directly.
`bazel run` still selects the original program. The runtime alone is also
available as `bazel build --config=dlss //crates/xrack-renderer-wgpu/native/ngx:runtime`.

The repository rule fetches only the required NGX files and Vulkan headers,
verifies their pinned SHA-256 digests and generates the project header.
The Windows bridge uses the Vulkan loader already opened by wgpu. A local
Vulkan SDK installation is unnecessary for this Bazel target.

## Building the application plug-in with CMake

Supply the SDK checkout, matching native library and project GUID. On Windows,
set VULKAN_SDK or pass -DVulkan_INCLUDE_DIR to point at the directory
containing vulkan/vulkan.h. Linux needs both the headers and the loader.

```powershell
cmake -S crates/xrack-renderer-wgpu/native/ngx -B .tools/ngx -DNGX_ROOT="$env:NGX_ROOT" -DNGX_LIBRARY="$env:NGX_LIBRARY" -DNGX_PROJECT_ID="$env:NGX_PROJECT_ID"
cmake --build .tools/ngx --config Release
cmake --install .tools/ngx --config Release --prefix .tools/ngx-install
```

Place the resulting `xrack_ngx.dll` or `libxrack_ngx.so` and the compatible
vendor Super Resolution runtime next to the actual executable in an
application-controlled directory. Use the platform library search rules
specified by the SDK. Do not load a bridge from a project, mod or asset
directory. For Bazel benchmarks stage a copy of the executable in a separate
directory, for example `.tools/rtx-bin/benchmarks/gpu_bench.exe`, along with
the plug-in and runtime. This keeps the Bazel output tree unchanged.

For RR, build against headers that include `nvsdk_ngx_helpers_dlssd_vk.h`
and stage the matching Ray Reconstruction runtime next to the executable.
Optional RR and profile entry points preserve compatibility with SR-only bridges.

## Selection and verification

- `XRACK_UPSCALER=auto` is the default. An explicit host quality takes
  precedence. Otherwise an installed bridge on an NVIDIA Vulkan device is
  probed. NGX must accept the adapter, instance and device extensions, report
  Super Resolution available, and accept the feature creation and evaluation.
- `XRACK_UPSCALER=dlss` requests DLSS Quality at two thirds of the output
  resolution per axis. A device or feature failure uses built-in temporal
  reconstruction for eligible views and logs the fallback.
- `XRACK_UPSCALER=temporal` selects XRack reconstruction. Use
  `XRACK_RENDER_QUALITY=quality` or `balanced` to choose its scale.
- `XRACK_UPSCALER=native` disables this reconstruction stage. The author can
  still specify the viewport's own render scale.

The direct path accepts full opaque 3D views of at least 1280 × 720 with
neutral or Reinhard display. Explicit `dlss` and `temporal` requests also
support an opaque, full-frame HDR source with grading, bloom, depth of
field and color-only scene effects. Reconstruction feeds the regular
linear postprocessing chain. Depth of field maps display pixels into the
original raster depth. Retained views, independent AA histories, scissored
views, custom effects that need depth or material buffers, and other
ineligible views retain their regular path. UI remains at display size.

With `XRACK_GPU_CAPABILITIES=1`, look for `XRack DLSS Super Resolution active`
and the input and output extents. `XRACK_UPSCALER=dlss` alone does not
verify NGX execution. Count `dlss_frames` in a completed GPU capture.
For explicit DLSS, `XRACK_DLSS_PROFILE` selects the requested input
size and matching NGX feature preset. The setting applies to SR and RR.

| Setting | 3840 × 2160 output uses | NGX preset |
| --- | --- | --- |
| `quality` (default) | 2560 × 1440 | MaxQuality |
| `balanced` | 2228 × 1252 | Balanced |
| `performance` | 1920 × 1080 | MaxPerf |

Quality uses two thirds per axis. Balanced uses 58% rounded to even
dimensions. Performance uses half the output dimensions. The UI remains
at display resolution. Old bridges without `xrack_dlss_profile_v1`
retain Quality. Always report both sizes and check actual evaluation
before comparing frame times. DX12 can run native Ray Query independently. The NGX
bridge here uses Vulkan only. Frame Generation is outside this bridge.

### Ray Reconstruction

Use the same SDK bundle. For a full-frame view with motion vectors and
material guides, request the following settings before launch.

```powershell
$env:XRACK_GPU_BACKEND = "vulkan"
$env:XRACK_UPSCALER = "dlss"
$env:XRACK_DLSS_RR = "1"
$env:XRACK_RAY_TRACING = "query"
$env:XRACK_RT_MODE = "path"
$env:XRACK_RT_STRIDE = "1"
$env:XRACK_GPU_CAPABILITIES = "1"
```

Hybrid mode also supports RR with stride 1. Disable debug channels and
wavefront tracing. RR replaces the XRack ray filter and SR evaluation
for this frame. The renderer passes linear HDR color, depth, motion,
jitter, camera matrices, material reflectance, world normal and roughness,
and an estimate of specular hit distance. Diffuse and specular guides use
metallic workflow approximations. Hair, clearcoat, transmission and custom
layered BRDFs can differ from the guide model.

Check for `XRack DLSS Ray Reconstruction active` and nonzero
`dlss_rr_frames`. Every RR evaluation also counts toward `dlss_frames`.
An unsupported device, old bridge, missing guides or RR evaluation failure
selects SR when available. Set `XRACK_DLSS_RR=0` to request SR alone.
The resolver resets history when changing between features.

A new SR or RR destination receives one tracked render attachment store
before NGX writes into it. This makes the first sampled image valid to
wgpu, including the first image after a resize. Discarded recordings do
not initialize the destination. When extents change, the renderer retires
GPU use of the old feature and acquires a replacement client on the same
Vulkan device before releasing the old one. This preserves device-level
NGX initialization across window size changes.

Run `dlss_first_image_survives_cold_start_and_output_recreation` in
`//examples/puzzle3d:material_layers_test` next to the installed bridge,
once with `XRACK_DLSS_RR=0` and once with `XRACK_DLSS_RR=1`. The test
checks RGB coverage and the selected feature after each size change.
The two `rr_quality_` tests check history cuts, continuous motion and
4K material changes. All three are opt-in GPU tests.

```powershell
python tools/profiling/gpu_bench.py --bin-dir .tools/rtx-bin --backend vulkan --adapter "RTX 4080" --require dedicated --scenes study --scale 3 --modes query --upscaler dlss --rounds 3 --output .tools/rtx-dlss
```

Compare to a separate run with `--upscaler native` and a new output directory.
The lab rejects a DLSS result with zero `dlss_frames`. The counter reports
successful NGX command recording. A completed benchmark additionally waits
for each GPU submission and checks the final readback.

The bridge initializes NGX once per active Vulkan device. Renderers that
share that device, such as title warmup and gameplay, keep separate feature
handles and parameter maps. The last client shuts NGX down after GPU work
completes. A different device cannot join an active session. Test updates
of the driver and the SDK on the actual device before enabling a release.

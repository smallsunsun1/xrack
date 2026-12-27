# Optional NVIDIA DLSS Super Resolution bridge

This is an experimental Vulkan plug-in for x86-64 Windows and Linux. It
implements Super Resolution through the [NVIDIA DLSS SDK](https://github.com/NVIDIA/DLSS).
Install Vulkan development headers and the loader, and supply an NGX project
GUID, the SDK checkout, and its matching native library. NVIDIA binaries and
headers are not part of XRack. Follow the SDK terms for distribution.

## Building the application plug-in

```powershell
cmake -S bindings/sdk/dlss-vulkan -B .tools/ngx -DNGX_ROOT="$env:NGX_ROOT" -DNGX_LIBRARY="$env:NGX_LIBRARY" -DNGX_PROJECT_ID="$env:NGX_PROJECT_ID"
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

The eligible path is a full, opaque 3D viewport of at least 1280 × 720,
using the standard neutral or Reinhard display path. Retained views,
custom postprocessing, bloom, independent AA history, scissored views and
other composite passes can bypass vendor reconstruction. UI draws keep the
output resolution. DX12 can run native Ray Query independently. The NGX
bridge here uses Vulkan only. Frame Generation and Ray Reconstruction are
outside this bridge.

```powershell
python tools/profiling/gpu_bench.py --bin-dir .tools/rtx-bin --backend vulkan --adapter "RTX 4080" --require dedicated --scenes study --scale 3 --modes query --upscaler dlss --rounds 3 --output .tools/rtx-dlss
```

Compare to a separate run with `--upscaler native` and a new output directory.
The lab rejects a DLSS result with zero `dlss_frames`. The counter reports
successful NGX command recording. A completed benchmark additionally waits
for each GPU submission and checks the final readback. The bridge uses a
single NGX context and releases it after the device is idle. Test updates
of the driver and the SDK on the actual device before enabling a release.

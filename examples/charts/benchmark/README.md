# Canvas performance comparison

The matched workloads render a 512 × 288 opaque surface at scale 1 on Metal. The rectangle case draws 512 disjoint fills. The path case draws 128 cubic strokes. Each runs with a static scene, one changing command, or a rebuilt drawing. The two frameworks alternate on the same adapter so each gets a turn going first.

XRack uses the window damage path against an offscreen texture by default. Qt uses the standard `QtQuick.Canvas` with `QQuickRenderControl`. Sparse frames use `Model.set` in XRack and `markDirty` in Qt. Rebuild frames clear and reconstruct the XRack command list and call `requestPaint` in Qt. Each sample waits for GPU completion. The static case also requests a render on every sample, so it measures repeated rendering of an unchanged scene. Native redraw scheduling, presentation latency, and steady-state overlapped throughput need a native-window benchmark.

Build XRack and a Qt 6.8+ desktop kit with Qt Quick and the private GUI headers.

```sh
bazel build //examples/charts:canvas_benchmark
cmake -S examples/charts/benchmark -B .tools/canvas-perf/qt-build \
    -DCMAKE_BUILD_TYPE=Release -DCMAKE_PREFIX_PATH=/path/to/Qt/macos
cmake --build .tools/canvas-perf/qt-build
python3 examples/charts/benchmark/compare.py \
    --qt .tools/canvas-perf/qt-build/qt_canvas_benchmark \
    --xrack bazel-bin/examples/charts/canvas_benchmark \
    --rounds 5 --frames 121 --output .tools/canvas-perf/run
```

The runner saves every round and the median P50 and P95 across rounds to `report.json`. Rectangular pixels must match across all selected backends. For XRack, the runner also compares the actual offscreen target with a fresh full repaint. Pick an odd frame count to sample the changed color in the final sparse and rebuild snapshots. Use `--render full` to measure XRack's full-redraw path separately.

For an XRack before-and-after comparison, save the baseline executable and its `.xr` workload outside the build output. Pass them as `--baseline` and `--baseline-workload` to include both baseline backends in each round. Keep imported `.xr` files available to each workload at its original relative paths.

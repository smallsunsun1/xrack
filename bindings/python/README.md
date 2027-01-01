# XRack Python bindings

`load_file(path)` compiles an `.xr` file and resolves its imports and assets. `load_mlir_file(path)` loads exported XRack MLIR and its file resources. Call `program.create(name)` to instantiate an exported component.

The Python API reads and writes public properties with `get` and `set`, restores declarative bindings with `reset`, and exposes callbacks through `on` and `invoke`. Coroutine handlers can be connected to void callbacks.

Public values include Python scalars and string lists, plus XRack types for lengths and percentages, colors and brushes, dates, times, fonts, styled text, images, records, input events and enums. The same types are used for property values and callback arguments and results.

```python
ui.set("accent", xrack.Color.from_hex("#536dfe"))
ui.set("spacing", xrack.Length(12))
ui.set("direction", xrack.LayoutDirection.RightToLeft)
```

`ui.get("names")` returns a string-list snapshot. `ui.string_model("names")` gives you the live model of a writable list. Use `ui.record_model("rows")` to append, replace, or delete individual records. A replacement keeps the row identity. XRack validates a new row against the schema before writing it. `ui.get("rows")` remains a snapshot.

Use the live models and UI-owned values such as images and records on the main thread. From a coroutine, pass plain data back and construct or inspect these values inside `call_on_ui`.

Run the existing asynchronous search UI with Python business logic:

```sh
bazel run //bindings/python:async_demo
```

Call `ui.run()` on Python's main thread. XRack owns the native window there and runs a standard `asyncio` loop on a dedicated Python thread. Synchronous callbacks run on the main thread. Coroutine handlers can use `asyncio.sleep`, `asyncio.open_connection`, and `asyncio.to_thread`. Use `await ui.call_on_ui(ui.set, "loading", True)` to make a UI change from a coroutine. The native binding uses `pyo3-async-runtimes` to return the result or exception to the caller's event loop. You can also pass an async startup function to `ui.run(main)`.

Closing the last window cancels outstanding asyncio tasks and waits for their cleanup. Coroutine cancellation is cooperative. Work already running in `asyncio.to_thread` follows Python's executor shutdown behavior. Start the native event loop once per process.

Use `ui.on_request("search", search, publish)` when a coroutine produces a result for the UI. The `.xr` callback is declared without a return value. The Python `search` coroutine can return any Python value accepted by `publish`, and only the latest request for that callback applies its result. Optional `on_start` and `on_error` hooks run on the UI thread, along with `publish`. See the asynchronous search example for how to update the loading state.

Use `await ui.invoke_async("result-label", item)` from a Python coroutine to retrieve an immediate XRack callback result. If the callback starts an asynchronous handler, the await finishes after the callback schedules the handler.

Build the native wheel with `bazel build //bindings/python:wheel`. Bazel generates `xrack/_native.pyi`, includes `py.typed`, and repairs Linux wheels for the manylinux target. Run `bazel test //bindings/python:wheel_test` to install and test the finished wheel with Bazel's Python. For example, install the macOS ARM64 build as follows:

```sh
bazel build //bindings/python:wheel
python3.11 -m venv /tmp/xrack-python-venv
/tmp/xrack-python-venv/bin/pip install bazel-bin/bindings/python/dist/xrack-0.17.0-cp311-abi3-macosx_13_0_arm64.whl
/tmp/xrack-python-venv/bin/python bindings/python/async_demo.py examples/async_demo/async.xr
```

### Bundled `.xr` modules

Import bundled modules from `xrack/ui/` in your `.xr` file and open it with `xrack.load_file("ui/app.xr")`. XRack looks for project-relative files first, then resolves `xrack/ui/` from the `xrack` package loaded by the current Python interpreter. This also works with `xrack.stubgen` and live reload.

```xr
import { ChartPoint, ChartSeries, LineChart } from "xrack/ui/charts.xr";
import { Canvas, Canvas2D } from "xrack/ui/canvas.xr";
```

For 3D charts, import `Bars3D`, `Scatter3D`, or `Surface3D` from `xrack/ui/charts3d.xr`. The module resolves its camera dependency from the same directory. [3D chart API](../../docs/controls.md#3d-charts)

For an orthographic minimap, import `SceneMinimap3D` from `xrack/ui/minimap3d.xr`. [3D minimap API](../../docs/controls.md#sceneminimap3d)

For measurements between 3D surface points, import `SceneMeasure3D` from `xrack/ui/measure3d.xr`. [Measurement API](../../docs/controls.md#scenemeasure3d)

Python can read and store `.xr` `surfaceanchor3d` properties as `xrack.SurfaceAnchor3D` values with `valid` and `position` fields. A default-constructed value represents an empty anchor. [Surface anchor API](../../docs/controls.md#surfaceanchor3d)

To play glTF animation clips, import `AnimationPlayer3D` from `xrack/ui/animation3d.xr`. [3D animation API](../../docs/controls.md#animationplayer3d)

Import `PlaneDrag3D`, `AxisDrag3D`, `RotationDrag3D`, or `ScaleDrag3D` from `xrack/ui/drag3d.xr` to interactively move, rotate, or resize 3D objects. [3D drag API](../../docs/controls.md#planedrag3d)

The same module provides `SceneSelection3D` and `SelectionOperation3D` for click and marquee selection using stable scene-node references. [Scene selection API](../../docs/controls.md#sceneselection3d)

For visible 3D transform handles, import `TransformGizmo3D` from `xrack/ui/transform_gizmo3d.xr`. [3D transform gizmo API](../../docs/controls.md#transformgizmo3d)

The same module provides `GroupTransformGizmo3D` for moving, rotating, and uniformly scaling selected objects around a shared pivot. [Group transform API](../../docs/controls.md#grouptransformgizmo3d)

Use `TransformHistory3D` to save committed transform snapshots and replay them by stable node reference. [Transform history API](../../docs/controls.md#transformhistory3d)

Import `PdfView` or `PdfMultiPageView` from `xrack/ui/pdf.xr` to display pages supplied by a host. [PDF view API](../../docs/controls.md#pdf-preview)

### Typed bindings and live reload

From an installed package, run `python -m xrack.stubgen ui/async.xr -o async_ui.pyi`. This writes `async_ui.py` and `async_ui.pyi` together. Import `AsyncDemo` from `async_ui` to use typed properties such as `ui.query` and typed callback registration such as `ui.on_search(handler)`. Re-run the generator after changing the component's public API.

Open the Python example as a reloadable application with `bazel run //bindings/python:async_demo -- --live --project "$PWD"`. You can also pass `live=True` to `xrack.load_file` or to a generated component constructor. On Unix, open the project directory in VS Code and run **XRack: Sync Editor to Running App** to attach.

Format Python sources with `bazel run //bindings/python:format -- <files>`.

Run the binding tests with `bazel test //bindings/python:binding_test`. On a desktop session, run `bazel test //bindings/python:window_test` to exercise an actual window, and add `--test_arg=--close-early` to test cancellation.

## Signals

`ui.signals()` returns names and parameter types. Keep the `Connection` returned by `ui.connect(name, handler)` while listening. Connect and disconnect on the UI thread. A signal handler is synchronous and returns no result. A context manager scopes the subscription.

```python
with ui.connect("score", lambda player, points: print(player, points)):
    ui.invoke("hit", 2)
```

The generated wrapper spells this subscription `connect_score(handler)` and decodes typed payloads. Fixed functions have a callable wrapper without an `on_*` override. Use `on` only for replaceable callbacks.

## PyPI releases

The Python workflow builds CPython 3.11+ wheels for macOS ARM64, Linux ARM64 and x86-64, and Windows ARM64 and x86-64. The macOS wheel targets macOS 13 or later. Linux wheels are repaired and checked for the manylinux glibc 2.39 baseline. Each job installs its wheel into a clean virtual environment and runs the binding tests.

A stable version tag on `main` publishes the five verified wheels. The tag must match the workspace version and the wheel version. For the first release, configure a PyPI pending publisher for the distribution `xrack` with owner `smallsunsun1`, repository `xrack`, workflow `python.yml`, and GitHub environment `pypi`.

Generated modules also expose frozen dataclasses for custom `.xr` records and
enum variants. A property declared as `[SearchRow]` appears as
`list[SearchRow]` in the generated module. Getters return snapshots and setters
convert the generated values into XRack records. The same typed values can be
passed to generated callback wrappers. Existing void callback handlers can
still return a coroutine. The explicit `ui.record_model("rows")` API provides
live row-level updates through native records. A model follows replacements of its
owning property. Use `model.key(index)` and `model.index_of(key)` across insertions
and `model.move_row(source, destination)`. Removing the row or replacing the
entire list invalidates the old key.

For an exported global, `Schedule.day` is available through
`ui.get("Schedule.day")` or the generated `ui.schedule_day` property.
Callbacks, functions, signals and models use the same qualification rules.
The generated record codec preserves the element type of empty integer
and date lists, including fields nested inside enum payloads. See the
[SDK matrix](../host/README.md) for portable values and per-host features.

Run `bazel test //bindings/python:typed_records_test` for the nested-record
and enum-payload example shared with the C++ bindings.

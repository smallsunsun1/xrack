# XRack C++20 host bindings

Compile the UI and extract its public interface with `xrackc`. Generate the
header with the C++ binding generator. Use the same `.xr` source for the
interface and the MLIR artifact.

```sh
xrackc --emit interface --host-target cpp app.xr -o app.json
xrackc --emit mlir app.xr -o app.mlir
bazel run //bindings/cpp:generate -- app.json -o app.hpp --namespace app
```

For a Bazel project, declare the generator and compiler as build tools and link
the generated header with `//bindings/cpp:xrack_cpp`. The SDK checks the
interface when it opens the MLIR file. Regenerate the header after a change to
the public schema.

## Signals and fixed functions

Generated functions expose `invoke_*`. Replaceable callbacks additionally expose `on_*`. For signals the generated `connect_*` returns a move-only `xrack::Connection`. Keep it on the component thread. Its destructor disconnects, and `disconnect()` can stop delivery earlier. A disconnected guard can safely outlive the sender.

```cpp
auto connection = ui.connect_aimed([](xrack::Point3D world) {
    std::cout << world.x << ", " << world.z << '\n';
});
ui.invoke_aim({12.5, 7.0});
connection.disconnect();
```

The [binding fixture](../host_probe.xr) uses logical pixels for `point2d` and world units for `point3d`.

## Prebuilt CMake SDK

The release archives cover macOS ARM64, Linux x64 and ARM64, and Windows MSVC
x64 and ARM64. Select the archive for your native compiler and application
architecture. Build with a C++20 compiler, CMake 3.20 or later, and Python
3.10 or later.

Extract the SDK archive separately from your source tree and point CMake at
its root with `-DCMAKE_PREFIX_PATH=/path/to/xrack-cpp-sdk`. The CMake helper
runs the bundled compiler and header generator. It uses Python 3.10 or later
during the build.

```cmake
find_package(XRack CONFIG REQUIRED)
add_executable(my_app main.cpp)
target_link_libraries(my_app PRIVATE XRack::XRack)
xrack_target_sources(my_app PRIVATE ui/app.xr NAMESPACE app)
```

The SDK installs its `.xr` modules under `share/xrack/ui`. Use the SDK import
path directly in `ui/app.xr`:

```xr
import { Canvas, Canvas2D } from "xrack/ui/canvas.xr";
```

The SDK's `bin/xrackc` and `bin/xrack-lsp` find these modules automatically.
Both prefer source-relative imports, then optional `XRACK_IMPORT_PATH` search
directories, then the installed SDK's `share` directory. Use the XRack VS Code
extension for import path and symbol completion, automatic import edits, and
navigation. To edit against a specific SDK version, point `xrack.server.path`
at that SDK's `bin/xrack-lsp` (`xrack-lsp.exe` on Windows).
`xrack_target_sources()` regenerates the MLIR and header after an installed
`.xr` module changes.

To build and run the bundled Canvas example from the unpacked SDK:

```sh
cmake -S <sdk>/examples/consumer -B build -DCMAKE_PREFIX_PATH=<sdk>
cmake --build build --config Release
ctest --test-dir build -C Release --output-on-failure
cmake --build build --config Release --target run_canvas
```

When using a Visual Studio generator on Windows, select `-A x64` or `-A ARM64`
at configuration time to match the SDK. In your own executable targets, copy
`$<TARGET_FILE:XRack::XRack>` next to the executable on Windows, as shown in
`examples/consumer/CMakeLists.txt`.

Include `app.hpp` from the C++ source. Pass `DEPENDS` to
`xrack_target_sources` to track application imports and other build inputs.
The target property `XRACK_MLIR_FILES` lists the generated UI modules. Ship
those modules, any resources they reference and the SDK shared library with the
application. The SDK archive includes a standalone example under
`examples/consumer`.

Use the generated component's `embed(width, height, scale)` method to create
an `xrack::EmbeddedView` when the host owns the native window and event loop.
Set the view size in physical pixels and forward logical mouse, wheel, keyboard,
focus, and IME events on the UI thread. `render()` returns an owned RGBA8
bitmap for the host to present. Keep the bitmap alive while using its
`rgba()` span. Schedule timed redraws using `next_frame_delay()`.
On macOS, `cmake --build build --target run_embedded` runs the AppKit
consumer example with XRack mounted in one part of its native window.

Build and validate the archive locally with:

```sh
python3 tools/release/package_cpp_sdk.py build --window
```

`--window` also runs the native coroutine smoke test. On each host, CI uses a
relocated SDK to compile both consumers, run their headless checks and verify
that modifying an installed module rebuilds the generated UI.

Exported component properties and callbacks use C++ value types. Records
become structs and enums become `std::variant` values. See the
[SDK matrix](../host/README.md) for the complete portable set, including
`xrack::Date`, `xrack::Time` and `xrack::ColorScheme`. The C ABI uses Rust-owned
opaque handles. A read-only property exposes a getter.

Getters return snapshots of lists. Use the setter for a whole replacement or
`model_rows()` for row edits. The model resolves its owner on every operation.
A detached handle reports that the component has closed. The model of a read-only
property has no mutating methods. An exported global uses its name as a prefix.

```cpp
ui.set_schedule_day({2028, 2, 29});
auto saved = ui.model_schedule_saved();
saved.append(row);
auto key = saved.key(0);
if (auto index = saved.index_of(key)) {
    auto current = saved.at(*index);
    current.label = "Updated";
    saved.replace(*index, current);
}
```

A key follows the row when it moves and expires on removal or a whole-model
replacement. Run all these operations on the component thread.

Void callbacks accept `on_*_async` for handlers that return `xrack::Task`.
Use `co_await xrack::next_ui_turn()` to schedule the continuation on the next
UI turn. `co_await xrack::background(work)` runs a function on a worker thread
and returns its result on the UI thread.

```cpp
ui.on_search_async([&](std::string query) -> xrack::Task {
    auto rows = co_await xrack::background([query] { return run_search(query); });
    ui.set_rows(rows);
});
ui.run();
```

Keep components and XRack handles on the creating thread. Pass plain,
thread-safe data to background work. The component owns suspended tasks until
its window loop exits. Closing it destroys the suspended tasks on the UI
thread. Worker functions already running may finish independently. Their
results are dropped if their task or event loop has closed. Synchronous
callbacks with a return value produce that value on the UI thread.

Try the example and the two binding tests.

```sh
bazel run //bindings/cpp:async_demo
# Open the window, trigger one search and close after delivering its result.
bazel run //bindings/cpp:async_demo -- --smoke
bazel test //bindings/cpp:binding_test //bindings/cpp:coroutine_test
```

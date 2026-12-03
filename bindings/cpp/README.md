# XRack C++20 host bindings

Compile the UI and extract its public interface with `xrackc`. Generate the
header with the C++ binding generator. Use the same `.xr` source for the
interface and the MLIR artifact.

```sh
xrackc --emit interface app.xr -o app.json
xrackc --emit mlir app.xr -o app.mlir
bazel run //bindings/cpp:generate -- app.json -o app.hpp --namespace app
```

For a Bazel project, declare the generator and compiler as build tools and link
the generated header with `//bindings/cpp:xrack_cpp`. The SDK checks the
interface when it opens the MLIR file. Regenerate the header after a change to
the public schema.

## Prebuilt macOS ARM64 SDK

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

Include `app.hpp` from the C++ source. Pass `DEPENDS` to
`xrack_target_sources` to track imported `.xr` files and other build inputs.
The target property `XRACK_MLIR_FILES` lists the generated UI modules. Ship
those modules, any resources they reference and the SDK dylib with the
application. The SDK archive includes a standalone example under
`examples/consumer`.

Build and validate the archive locally with:

```sh
python3 tools/package_cpp_sdk.py build --window
```

`--window` also runs the native coroutine smoke test. CI runs the headless
consumer test from a relocated copy of the SDK.

Exported component properties and callbacks use C++ value types. Records
become structs and enums become `std::variant` values. The supported values
are booleans, integers, floats, UTF-8 strings, lengths, colors, records, enums,
and lists of integers, strings or records. Lists returned by getters are
snapshots. Use the setter to replace a list. A read-only property exposes a
getter. The C ABI uses Rust-owned opaque handles.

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

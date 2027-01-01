# XRack host bindings

Use [host_probe.xr](host_probe.xr) to follow an exported record, enum, property, or callback from the UI into a host. [parity_test.rs](parity_test.rs) exercises the Rust AOT and interpreter paths with this component. The C++, Python and Chrome tests consume the same source.

| Host | Typed interface | Entry point at runtime |
| --- | --- | --- |
| [JavaScript and TypeScript](web/README.md) | Generate a wasm-bindgen API from compiled .xr definitions with `xrack_build::compile_web`. | [Chrome host](../crates/xrack/src/web/mod.rs) and [playground](../examples/web/README.md) |
| [Python](python/README.md) | [stubgen.py](python/xrack/stubgen.py) reads the compiler interface. PyO3 generates the native extension stubs. | [PyO3 component](python/src/lib.rs) and [value conversions](python/src/values/mod.rs) |
| [C++](cpp/README.md) | [generate.py](cpp/generate.py) generates C++20 wrappers over [host.h](c/include/xrack/host.h). | [C ABI](c/mod.rs), [values](c/values.rs), [record models](c/models.rs) and [embedded views](c/embedded.rs) |
| [Android](../docs/mobile-sdk.md) | The [compiler](../crates/xrack-compiler/src/mobile_bindings.rs) emits Kotlin. | [XRackSurfaceView](../platforms/android/embedded/XRackSurfaceView.kt) calls the [JNI bridge](mobile/android/view/mod.rs). |
| [iOS](../docs/mobile-sdk.md) | The same compiler emits Swift. | [XRackComponent](../platforms/ios/embedded/XRackComponent.swift) and [XRackView](../platforms/ios/embedded/XRackView.swift) use the shared C ABI and [iOS entry points](mobile/ios/mod.rs) in XRackMobileCore. |

## Shared contract

The [SDK matrix](host/README.md) lists portable types, live list access, globals,
callbacks, methods and signals. Use the target check before packaging. For example,
`xrackc --emit interface --host-target cpp app.xr -o app.json` validates nested
fields and reports the offending member before generating a C++ header.

Update [host types](host/types.json) for scalar wire representations and list
elements. Change [capabilities](host/capabilities.json) for supported operations
or an interface version change. Run `python3 tools/ci/host_types.py --write`
to refresh the compiler, MLIR verification, C ABI, standalone generators and
matrix. Run it without `--write` to check the generated output.

## Where changes belong

- The [interpreter](../crates/xrack-interpreter/src/host.rs) validates record schemas, handles live row edits and enforces property access. The [native host library](host/lib.rs) shares typed list construction and [saved state](host/state.rs) between C and JNI. Each adapter owns its language's handles, exceptions and calling conventions.
- Python value classes live under [python/src/values](python/src/values). Register each public wrapper in `bridge_values!` and check the Python exports in [values.py](python/xrack/values.py).
- The [standard UI module directory](../crates/xrack/ui) supplies `//crates/xrack:ui_modules`. The Python build stages these files at `xrack/ui/` and [checks the wheel](python/verify_wheel.py) against the source tree. The C++ SDK and compiler bundles install them at `share/xrack/ui/`.
- [abi.rs](abi.rs) compiles the [C ABI](c/mod.rs) for both desktop and iOS. Only iOS builds add [mobile/ios](mobile/ios). Keep the shared headers in [c/include/xrack](c/include/xrack) and C++ wrappers in [cpp/include/xrack](cpp/include/xrack). The desktop SDK still installs `<xrack/host.h>`.
- [Android JNI](mobile/android/mod.rs) translates JVM exceptions and values. Rendering and Android view handles live in [view](mobile/android/view) and cross-platform audio workers in [voice.rs](mobile/voice.rs).
- Kotlin, Swift and Objective-C host implementations live in [platforms](../platforms/README.md). The [SDK build](sdk/README.md) assembles those implementations with the language bindings. Test apps and UI automation live in [tests/mobile](../tests/mobile/README.md).

## Checks

Run the host checks from the repository root.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings:parity_test //bindings/cpp:binding_test //bindings/cpp:coroutine_test \
  //bindings/python:binding_test //bindings/python:typed_records_test //bindings/python:wheel_test \
  //bindings/mobile:saved_state_test //tests/mobile:package_sdk_test \
  //tests/mobile:embedded_parity_test //tests/mobile:composition_host_parity_test //tests/mobile:live_types_test
```

For changes to native libraries or platform APIs, also exercise the [packaged Android and iOS consumers](../docs/mobile-sdk.md).

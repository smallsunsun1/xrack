# XRack host bindings

Use [host_probe.xr](host_probe.xr) to follow an exported record, enum, property, or callback from the UI into a host. [parity_test.rs](parity_test.rs) exercises the Rust AOT and interpreter paths with this component. The C++ and Python tests consume the same source.

| Host | Typed interface | Entry point at runtime |
| --- | --- | --- |
| [Python](python/README.md) | [stubgen.py](python/xrack/stubgen.py) reads the compiler interface. PyO3 generates the native extension stubs. | [PyO3 component](python/src/lib.rs) and [value conversions](python/src/values.rs) |
| [C++](cpp/README.md) | [generate.py](cpp/generate.py) generates C++20 wrappers over [host.h](cpp/include/xrack/host.h). | [C ABI](cpp/src/lib.rs), [values](cpp/src/values.rs), [record models](cpp/src/models.rs) and [embedded views](cpp/src/embedded.rs) |
| [Android](../docs/mobile-sdk.md) | The [compiler](../crates/xrack-compiler/src/mobile_bindings.rs) emits Kotlin. | [XRackSurfaceView](../crates/xrack-platform-winit/android/dev/xrack/platform/XRackSurfaceView.kt) calls the [JNI bridge](mobile/android_view.rs). |
| [iOS](../docs/mobile-sdk.md) | The same compiler emits Swift. | [XRackComponent](mobile/swift/Sources/XRackMobile/XRackComponent.swift) and [XRackView](mobile/swift/Sources/XRackMobile/XRackView.swift) call the C ABI in XRackMobileCore. |

## Where changes belong

- The [interpreter](../crates/xrack-interpreter/src/host.rs) validates record schemas, handles live row edits and enforces property access. The [native host library](host/lib.rs) shares typed list construction and [saved state](host/state.rs) between C and JNI. Each adapter owns its language's handles, exceptions and calling conventions.
- Python value classes live under [python/src/values](python/src/values). Register each public wrapper in `bridge_values!` and check the Python exports in [values.py](python/xrack/values.py).
- The [standard UI module directory](../crates/xrack/ui) supplies `//crates/xrack:ui_modules`. The Python build stages these files at `xrack/ui/` and [checks the wheel](python/verify_wheel.py) against the source tree. The C++ SDK and compiler bundles install them at `share/xrack/ui/`.
- Keep Swift sources in the [Swift package layout](mobile/swift). The [packager](mobile/package_sdk.py) preserves paths under `Sources/` and includes `Plugins/` when the compiler is bundled. Extension-safe code belongs in `Sources/XRackShareInbox/`.

## Checks

Run the host checks from the repository root.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings:parity_test //bindings/cpp:binding_test //bindings/cpp:coroutine_test \
  //bindings/python:binding_test //bindings/python:typed_records_test //bindings/python:wheel_test \
  //bindings/mobile:saved_state_test //bindings/mobile:package_sdk_test \
  //bindings/mobile/consumer:embedded_parity_test //bindings/mobile/consumer:composition_host_parity_test
```

For changes to native libraries or platform APIs, also exercise the [packaged Android and iOS consumers](../docs/mobile-sdk.md).

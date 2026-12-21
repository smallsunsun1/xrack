# Native platform integration

An XRack mobile app can start in Rust or embed an XRack surface in a Kotlin or Swift application. This directory contains the platform entry points and services that the operating system loads directly. Rust owns shared state and algorithms.

| Directory | Responsibilities |
| --- | --- |
| [android/host](android/host) | NativeActivity, lifecycle and launch intents |
| [android/embedded](android/embedded) | SurfaceView, typed Kotlin APIs, embedded editing and SDK state storage |
| [android/input](android/input), [android/accessibility](android/accessibility), [android/window](android/window) | IME, drag and drop, accessibility and window behavior |
| [android/services](android/services) | Camera, notifications, documents and audio focus. The `sdk/` subdirectory contains adapters for embedded apps. |
| [android/compose](android/compose), [android/firebase](android/firebase) | Optional adapters for dependencies provided by the app |
| [ios/host](ios/host), [ios/input](ios/input) | Application entry, scene configuration, lifecycle and input |
| [ios/embedded](ios/embedded), [ios/services](ios/services), [ios/share](ios/share) | Typed Swift APIs, system services and share extensions |

## Ownership

- Rust handles the UI tree, layout, drawing and common events. Find the platform-specific Rust adapters in [xrack-platform-winit](../crates/xrack-platform-winit/src).
- The [voice jitter buffer](../crates/xrack-media/src/voice/jitter.rs) uses sequence numbers to schedule playback, handle prebuffering, absorb packet loss, reject replays and handle large jumps. The host retains PCM for each slot and plays audio or silence according to Rust's decision. Only scheduling state and sequence numbers cross the language boundary.
- The [mobile delivery protocol](../bindings/host/mobile.rs) validates, deduplicates and queues up to 128 messages in FIFO order. It retains the v1 file format. Android uses AtomicFile and coroutines. iOS uses an actor and atomic writes in the app's private directory. Acknowledge the head only after processing succeeds.
- Display callbacks append frame samples to a preallocated ring buffer. Rust restores chronological order and computes percentiles, missed budgets and CSV output on export. Recording each frame requires no extra JNI call.
- Decide whether a new service belongs in the standalone host, the SDK or both. JNI endpoints that depend on `xrack_mobile_runtime` link only into the SDK. Keep shared classes loaded by name, including `XRackAudioFocus`, available in both.

## Build and distribute

Use `//platforms/android:native_host` for a Rust app. For embedded apps, `//platforms/android:activity` compiles the shared source and embedding APIs for `//bindings/sdk:android_sdk`. Select one host per application. Older labels remain available as aliases. Kotlin files are grouped by responsibility and retain the `dev.xrack.platform` JVM package. Maven source archives restore the JVM package layout. Compose remains optional.

The [iOS targets](ios/BUILD.bazel) build the Objective-C host. For SwiftPM, [package_sdk.py](../bindings/sdk/package_sdk.py) maps the platform files to `Sources/XRackMobile` and `Sources/XRackShareInbox`. See the [XRackCompile plugin](../bindings/sdk/swift/Plugins/XRackCompile).

```sh
bazel build --config=android --config=mobile-sdk //platforms/android:native_host //bindings/sdk:android_sdk
bazel build --config=mobile-sdk //bindings/sdk:XRackMobileCore
bazel test //bindings/mobile:saved_state_test //tests/mobile:package_sdk_test //crates/xrack-media:mobile_voice_test
```

See [Android JNI](../bindings/mobile/android/mod.rs), [iOS C entry points](../bindings/mobile/ios/mod.rs), [SDK packaging](../bindings/sdk/README.md), [consumer fixtures](../tests/mobile/README.md), [Order Desk](../examples/mobile-extensions/README.md) and [device validation](../docs/mobile-validation.md).

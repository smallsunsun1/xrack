# Pocket Tasks for Android

Pocket Tasks is a native inspection checklist that shares its [.xr interface](../ios/touch.xr) and task model with the iOS example. `XRackActivity` connects Android window, input, accessibility, and dialog events to the Rust app, and XRack renders the interface with wgpu and Vulkan.

## Build and run

Use an ARM64 Android device with Vulkan support or a compatible emulator. Bazel downloads the pinned SDK, NDK, and ADB, so the shell commands work without pointing at a local Android SDK. Run them from the repository root with one device connected.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false //examples/android:app
apk="$(cd bazel-bin/examples/android && pwd -P)/app.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -n dev.xrack.android_demo/dev.xrack.platform.XRackActivity
```

The APK targets API 36 and supports API 26 and later. Try editing a task, swiping a row, rotating the display, and opening the keyboard. On Android 16, you can also check edge-to-edge layout and the system back gesture.

## Packaging and device tests

The `//examples/android:app_bundle` target builds an unsigned AAB. The `//examples/android:app_package_check` target checks APK and AAB packaging, including 16 KB alignment. The [detailed guide in Chinese](guide.zh-CN.md) includes exact emulator test commands and walkthroughs for tables, accessibility, input, and system integration. For consuming XRack from an existing Android application, see the [mobile SDK guide](../../docs/mobile-sdk.md#android).

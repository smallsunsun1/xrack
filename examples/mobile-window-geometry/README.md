# Mobile window geometry

Open the input field to show the software keyboard. The bottom button stays anchored above the occupied area and the label changes to **Keyboard overlaps view**. Closing the keyboard restores the viewport and the **Keyboard clear of view** label.

The [same .xr component](../../bindings/mobile/consumer/consumer.xr) runs in the standalone Rust app and the mobile SDK consumers. It reads geometry directly from its root window. See the [window geometry reference](../../docs/language.md#window-geometry) for the property types and coordinates.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-window-geometry:android_app \
  //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-window-geometry && pwd -P)/android_app.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_window_geometry/dev.xrack.platform.XRackActivity
```

Run `//bindings/mobile/consumer:embedded_android_ui_test` with the standalone APK and `--test_arg=--standalone-keyboard-geometry`. With the SDK consumer APK, use `--test_arg=--keyboard-geometry`. The SDK test also checks a host that has already applied the keyboard insets.

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-window-geometry:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The SwiftPM consumer's `--geometry` example runs in UIKit.

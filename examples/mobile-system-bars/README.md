# Mobile system bars

This sample reuses the embedded SDK's `SystemBarsConsumer`. Switching between light and dark updates the status bar icons. **Enter immersive mode** hides the bars and **Show system bars** restores them. Android may show a system gesture hint the first time.

Android hides the status and navigation bars. Swiping from an edge reveals them temporarily. iOS hides the status bar and asks UIKit to auto-hide the Home indicator. The layout still uses the native window's safe area.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-system-bars:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-system-bars && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-system-bars:android_bars_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

Launch `dev.xrack.mobile_system_bars/dev.xrack.platform.XRackActivity` manually or pass `--ez xrack-system-bars true` to the SDK example's `.EmbeddedActivity`. The device regression checks actual icon appearance, hide and restore behavior, and safe areas on a dedicated Android 36 emulator.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-system-bars:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The SwiftPM consumer opens the same screen with `--system-bars`. Its `testEmbeddedSystemBarsUseTheOwningController` case verifies UIKit status bar visibility and appearance.

[Rust window API](../../docs/desktop.md#移动端系统栏) · [Embedded SDK API](../../docs/mobile-sdk.md#移动端系统栏)

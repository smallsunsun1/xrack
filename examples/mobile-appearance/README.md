# Mobile system appearance

This standalone Rust app reuses the SDK's `AppearanceConsumer`. Increase the system font size on Android 14 or later to compare **Small type** and **Large type**. Switch the app language to Arabic to see **System direction** lay out from the right while **Explicit left to right** keeps its original direction. With system animations disabled, **Change width** moves the bar directly to its final width.

The custom badge reads `System.color-scheme()` through an application global and shows a light or dark palette. It reads `System.reduce-motion()` inside the child component. Toggle system appearance while the bar is expanded to see the badge update while the form retains its state.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-appearance:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-appearance && pwd -P)/android_app.apk"
embedded_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_appearance/dev.xrack.platform.XRackActivity
```

The device tests use a dedicated Android 36 emulator. The script tests both APKs and restores the system font, animation, and app language settings.

```sh
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-appearance:android_appearance_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$embedded_apk"
```

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-appearance:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Use simulator settings to change appearance and text size. The Xcode SDK consumer can open the same page with `--appearance`.

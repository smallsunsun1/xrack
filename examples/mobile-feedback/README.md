# Mobile haptic feedback

The same `.xr` component emits selection, light impact, success, and error callbacks. The Rust host calls `DesktopWindow::perform_haptic_feedback(HapticFeedback::Selection)` to request feedback on the window's event loop. The UI shows callback counts and whether the request was queued. Haptic output depends on the device and system settings.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-feedback:android_app
bazel run //bazel:adb -- install -r bazel-bin/examples/mobile-feedback/android_app.apk
bazel run //bazel:adb -- shell am start -W -n dev.xrack.mobile_feedback/dev.xrack.platform.XRackActivity
```

```sh
bazel run --config=ios-sim //examples/mobile-feedback:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Kotlin and Swift apps can request feedback from the same component callbacks using the [mobile SDK haptics API](../../docs/mobile-sdk.md#system-haptics).

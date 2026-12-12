# Native appointment pickers

This example applies native Android and iOS date and time selections to typed `.xr` properties. The example starts on February 28, 2028. Choose February 29 to test leap-day selection. Change the time from 14:37 to another minute and check that the seconds remain `28`. Reopen either picker and cancel to keep the previous choice. The form disables both actions while a picker is open.

```sh
bazel build --config=android //examples/mobile-schedule:android_app
apk="$(cd bazel-bin/examples/mobile-schedule && pwd -P)/android_app.apk"
bazel run //bazel:adb -- -s emulator-5570 install -r "$apk"
bazel run //bazel:adb -- -s emulator-5570 shell am start -W \
  -n dev.xrack.mobile_schedule/dev.xrack.platform.XRackActivity
```

```sh
bazel run --config=ios-sim //examples/mobile-schedule:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

[The standalone Rust host](app.rs) calls `DesktopWindow::pick_date` and `DesktopWindow::pick_time`. [The mobile SDK guide](../../docs/mobile-sdk.md#select-a-date-or-time) shows how to use the same `.xr` properties from Kotlin or Swift.

## Verify

```sh
bazel test //examples/mobile-schedule:parity_test //crates/xrack-platform-winit:async_test
```

For the Android device test, build `//examples/mobile-schedule:android_app` and `//bindings/mobile/consumer:android_sdk_consumer` with `--config=android --config=mobile-sdk`. Run the test with the two APK paths and a dedicated English-language emulator.

```sh
bazel test //bindings/mobile/consumer:embedded_android_ui_test --test_output=all \
  --test_arg=--serial=emulator-5570 \
  --test_arg=--apk=/absolute/path/to/android_sdk_consumer.apk \
  --test_arg=--native-schedule \
  --test_arg=--schedule-standalone-apk=/absolute/path/to/android_app.apk
```

For iOS, install the standalone app in the simulator and generate the SwiftPM fixture using `bindings/mobile/verification/make_ios_consumer.py --native-schedule`. The `XRackConsumer` scheme runs `NativeScheduleUITests` against both apps.

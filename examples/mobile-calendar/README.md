# Add an event to the calendar

Tap **Add appointment** or **Add all-day event** to open a prefilled calendar editor. The standalone Rust app and the Kotlin and Swift SDK examples use the same [calendar.xr](calendar.xr) page. The timed example represents 12:00–13:15 UTC on June 15, 2030. The all-day example supplies June 15 through the exclusive end date of June 16.

The Android app reports that it opened a calendar app. On iOS, the sample reports whether the user saved or canceled the draft. [Standalone Rust API](../../docs/desktop.md#add-an-event-to-the-system-calendar) · [Kotlin and Swift APIs](../../docs/mobile-sdk.md#add-an-event-to-the-system-calendar)

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-calendar:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-calendar && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5554 install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- \
  -s emulator-5554 shell am start -W -n dev.xrack.calendar_editor/dev.xrack.platform.XRackActivity
```

The UI test uses the English interface of [Fossify Calendar](https://github.com/FossifyOrg/Calendar) with a local calendar on a test emulator. Select Fossify as the default handler for adding an event before running the test, or use a test emulator where Fossify is the only handler. The test checks the prefilled fields, the timed event in the device time zone, the all-day date range, and return to each app. On an emulator without a calendar handler, add `--test_arg=--expect-no-handler` to exercise the unavailable result.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-calendar:android_ui_test \
  --test_output=all --test_arg=--serial=emulator-5554 \
  --test_arg="--apk=$apk" --test_arg="--sdk-apk=$sdk_apk"
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-calendar:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2

python3.11 bindings/mobile/verification/make_ios_consumer.py \
  --calendar-editor --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-calendar-editor
TEST_RUNNER_XRACK_TEST_STANDALONE_CALENDAR=1 xcodebuild \
  -project /tmp/xrack-calendar-editor/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "id=$simulator_id" -parallel-testing-enabled NO \
  -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

Use a simulator with a local calendar for the save test. Enable `TEST_RUNNER_XRACK_TEST_STANDALONE_CALENDAR` after installing the standalone app on that simulator to test both apps in the same run.

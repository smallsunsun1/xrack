# Field Reports

Open a report in a narrow window and edit its draft. Rotate the phone to landscape to see the report list and detail side by side. Rotate back and use **Back to list** or the platform Back gesture to return. The selected report, draft edits, and **Show site information** state are retained while the layout changes.

The [same .xr file](reports.xr) works in a standalone Rust app and the Android and SwiftPM SDK fixtures. `AdaptiveListDetail` takes its breakpoint input from `Window.content-width`, after the example reserves its own padding. [Adaptive list and detail reference](../../docs/controls.md#adaptive-list-and-detail)

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-adaptive:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-adaptive && pwd -P)/android_app.apk"
embedded="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test //examples/mobile-adaptive:android_ui_test --test_output=all \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" --test_arg="--embedded-apk=$embedded"
```

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-adaptive:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Generate the SwiftPM consumer with `bindings/mobile/verification/make_ios_consumer.py --source examples/mobile-adaptive/reports.xr`. Launch it with `--adaptive-reports` or run `ConsumerUITests.testSwiftSDKAdaptiveReportsKeepsTheDetailAcrossRotation`.

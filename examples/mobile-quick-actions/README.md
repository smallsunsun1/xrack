# Orders app shortcuts

Tap **Publish shortcuts**, go to the Home Screen, and long-press the **XRack Orders** icon. Choose **Review order 42** to open an order. Return to the Home Screen and choose **Review order 43** to change the order in the existing app. **Remove shortcuts** clears both entries. The order summary and delivery count come from the same [`.xr` file](../../bindings/mobile/consumer/app_links.xr) in Rust AOT and the Android and iOS SDK consumers.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-quick-actions:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-quick-actions && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- -s emulator-5554 install -r "$apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-quick-actions:android_ui_test --test_output=all \
  --test_arg=--serial=emulator-5554 --test_arg="--apk=$apk" --test_arg="--sdk-apk=$sdk_apk"
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-quick-actions:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Generate a separate Xcode project against a locally staged SwiftPM SDK. Its app icon is **XRack SDK Orders**.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py \
  --app-shortcuts --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-orders
xcodebuild -project /tmp/xrack-orders/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "platform=iOS Simulator,name=iPhone 16 Pro,OS=18.2" \
  -parallel-testing-enabled NO -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

To include the standalone app in the same test run, install its Bazel build on that simulator and set `TEST_RUNNER_XRACK_TEST_STANDALONE_SHORTCUTS=1` when running `xcodebuild`.

# Offline downloads

This page saves a download ID with the app's state, displays progress from the platform, and reads the completed file from app-owned storage. The system download continues while the page stops observing it. Standalone Rust and the Kotlin and Swift SDK hosts use the same `.xr` page and native transfer services.

Start the test server on the development machine.

```sh
python3.11 examples/mobile-downloads/serve_fixture.py
```

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-downloads:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-downloads && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- -s emulator-5570 install -r "$apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-downloads:android_ui_test --test_output=all \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$sdk_apk" --test_arg="--standalone-apk=$apk"
```

The test starts a download, kills the background app process, and reopens the saved task. It also checks a readable file, a canceled download, and an HTTP 404 response.

Use an emulator with a system-validated network. The fixture's `/generate_204` endpoint can serve as the connectivity probe on an isolated test emulator.

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-downloads:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Open **XRack Offline** and tap **Start download**. You can switch to another app and reopen XRack Offline to inspect the transfer. The standalone example's URL field accepts another HTTP or HTTPS endpoint. On iOS, the sample's local HTTP policy is intended for the development server.

```sh
python3.11 bindings/mobile/verification/make_ios_consumer.py --downloads \
  --local-package /path/to/XRackMobile --version 0.13.0 --out /tmp/xrack-downloads-app
xcodebuild -project /tmp/xrack-downloads-app/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination 'platform=iOS Simulator,name=iPhone 16 Pro,OS=18.2' \
  -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

The Xcode fixture uses the SDK's compile plugin and forwards background URL session events from its app delegate. The tests background the app during transfer, reopen the completed file after relaunch, and exercise cancellation and server errors. [SDK background download API](../../docs/mobile-sdk.md#background-downloads)

Set `TEST_RUNNER_XRACK_TEST_STANDALONE_DOWNLOADS=1` when invoking the Xcode tests to include the standalone app installed on the same simulator. [Standalone download API](../../docs/desktop.md#mobile-background-downloads)

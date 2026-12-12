# Browser authorization

The standalone Rust app and the Kotlin and Swift SDK consumers use the same `signin.xr` page. **Open sign-in page** opens the test authorization page in the system browser. Choose **Approve the fixture request** or **Decline the fixture request** to return to XRack. You can also return to XRack with the app switcher and tap **Cancel sign-in** to invalidate that request.

The example uses a private HTTPS provider at `https://localhost:9443/authorize`. Supply a development certificate for `localhost` and trust its issuer on the dedicated test device or simulator.

```sh
python3.11 examples/mobile-browser-auth/serve_fixture.py \
  --certificate /path/to/localhost.pem --key /path/to/localhost.key
```

## Android

Forward the test port to the emulator and use a browser that trusts the development certificate and opens links in apps. Firefox offers an **Open links in apps** setting for this. [Firefox Android link settings](https://support.mozilla.org/en-US/kb/set-firefox-android-open-links-native-apps)

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-browser-auth:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-browser-auth && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- -s emulator-5554 reverse tcp:9443 tcp:9443
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-browser-auth:android_ui_test \
  --test_output=all --test_arg=--serial=emulator-5554 \
  --test_arg="--apk=$apk" --test_arg="--sdk-apk=$sdk_apk"
```

## iOS

```sh
xcrun simctl keychain "$simulator_id" add-root-cert /path/to/development-root.pem
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-browser-auth:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Generate and test an independent SwiftPM consumer against a locally staged SDK.

```sh
python3.11 bindings/mobile/verification/make_ios_consumer.py \
  --browser-authorization --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-browser-auth
xcodebuild -project /tmp/xrack-browser-auth/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "id=$simulator_id" -parallel-testing-enabled NO \
  -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

Set `TEST_RUNNER_XRACK_TEST_STANDALONE_OAUTH=1` to also test the Bazel app installed on that simulator.

The fixture supplies a sample code on approval. In an application, send the returned code, verifier and redirect URI to the configured provider's token endpoint. Route the incoming redirect to the same transaction that opened the browser and keep its state in memory. [Rust API](../../docs/desktop.md#mobile-browser-authorization) · [Kotlin and Swift APIs](../../docs/mobile-sdk.md#browser-authorization)

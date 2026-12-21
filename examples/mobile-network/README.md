# Mobile network status

The same `NetworkConsumer` shows the default network path, metered status, low data mode, and sample count in the standalone Rust app and embedded SDK. An app can show an offline notice or defer background sync on a constrained connection. **Stop monitoring** ends observation and keeps the last sample.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-network:android_app //tests/mobile:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-network && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/tests/mobile && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-network:android_network_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

Use a dedicated Android 36 emulator. The regression toggles airplane mode, Wi-Fi, and mobile data and restores the original settings. To run manually, launch `dev.xrack.mobile_network/dev.xrack.platform.XRackActivity` or pass `--ez xrack-network true` to the SDK sample's `.EmbeddedActivity`.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-network:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

The SwiftPM consumer opens the same screen with `--network`. Its Xcode project includes `testEmbeddedNetworkMonitorStopsOnRequest`.

[Rust API](../../docs/desktop.md#mobile-network-state) · [Kotlin and Swift API](../../docs/mobile-sdk.md#network-status)

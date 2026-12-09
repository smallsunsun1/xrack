# XRack Device Lock

Click **Verify device owner** to open system authentication. After a successful check, the sample note becomes visible. Click **Lock note** to lock it again. It stays locked if authentication is canceled or if the device has no screen lock. The standalone Rust app and Kotlin and Swift SDK tests reuse `authentication.xr`.

The Rust host uses `spawn_local` in the `.xr` callback to await `DesktopWindow::authenticate_device("Unlock private notes")`. Only `DeviceAuthentication::Authenticated` opens the protected screen. Handle `Canceled` by returning to the lock screen and `Unavailable` by asking the user to configure a device lock. A system call failure returns `Err`. The application owns session and storage policy. [Rust entry point](app.rs) · [Kotlin and Swift API](../../docs/mobile-sdk.md#设备认证)

## Android

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-authentication:android_app \
  //bindings/mobile/consumer:android_sdk_consumer
bin="$(bazel info bazel-bin --config=android --config=mobile-sdk)"
bazel test --config=mobile-sdk //examples/mobile-authentication:android_authentication_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--standalone-apk=$bin/examples/mobile-authentication/android_app.apk" \
  --test_arg="--sdk-apk=$bin/bindings/mobile/consumer/android_sdk_consumer.apk"
```

Replace the serial with a running test emulator. With no screen lock, the test checks the unavailable state. On a disposable test emulator with a PIN, pass `--test_arg=--pin=<test-pin>` to test cancellation, retry, PIN authentication, and relocking.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-authentication:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

On a test device, verify Face ID, Touch ID, or passcode authentication. Generate the Xcode consumer with the current SDK, for example `bindings/mobile/verification/make_ios_consumer.py --device-authentication --version 0.13.0 --local-package <unpacked-sdk> --out <project-directory>`. Install the standalone example on the same simulator and run `DeviceAuthenticationUITests`. Both paths should stay locked after cancellation or unavailable authentication and allow retries.

On a simulator that supports Face ID, enable **Enrolled** under **Features → Face ID**. Click **Verify device owner** and choose **Matching Face**. Check for **Verified**, then click **Lock note** to lock it again. [Simulator Face ID testing](https://dipinkrishna.com/blog/2026/10/face-id-ios-simulator-command-line/)

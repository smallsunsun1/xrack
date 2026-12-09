# XRack Location

The page shows whether the system grants approximate or precise location access. Click **Open location settings** to change authorization. The accuracy label refreshes when the app returns to the foreground.

Click **Request location access** to request while-in-use access, then **Get location** for one fix. **Track location** streams coordinates and horizontal accuracy. Click **Stop tracking** or leave the app to end the subscription.

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-location:android_app
bazel run //bazel:adb -- -s emulator-5570 install -r \
  "$(pwd)/bazel-bin/examples/mobile-location/android_app.apk"
bazel run //bazel:adb -- -s emulator-5570 shell am start -W -n \
  dev.xrack.mobile_location/dev.xrack.platform.XRackActivity
```

After clicking **Get location** in the Android emulator, inject a test coordinate. ADB takes longitude first, then latitude.

```sh
bazel run //bazel:adb -- -s emulator-5570 emu geo fix -122.031 37.332
```

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-location:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Set the coordinates with `xcrun simctl location <UDID> set 37.332,-122.031` and remove them with `xcrun simctl location <UDID> clear` when finished.

## Regression tests

`bazel test //examples/mobile-location:parity_test` checks callbacks, permission and tracking state, and coordinate display in both Rust AOT and the MLIR interpreter. Native UI tests use the system permission sheet and simulated coordinates to check streaming updates, stopping on request, and stopping when the app leaves the foreground.

The Android test uses a booted API 31 or later emulator and covers both precise and approximate grants. It enables a mock location source for the test and removes it afterward. Build the APK first and record its real path because a later host-platform build may update the `bazel-bin` symlink.

```sh
apk="$(cd bazel-bin/examples/mobile-location && pwd -P)/android_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-location:android_location_ui_test \
  --test_arg="--apk=$apk" --test_arg=--serial=emulator-5570
```

On iOS, XCTest covers denied access, while-in-use access, and a single location fix. Use a simulator runtime that matches Xcode. The example below uses Xcode 27.2 and iOS 27.2. With Xcode 27.2 and iOS 18.2, an XCTest logging callback may crash after the permission sheet closes. On iOS 18.2, you can launch the demo and inject coordinates directly as described above. [Apple location simulation](https://developer.apple.com/documentation/xcode/simulating-location-in-tests) · [Chromium's XCTest logging crash report](https://chromium.googlesource.com/chromium/src/+/0a50e97c47f570ed9a414dedbe89e4f58b2885f5)

```sh
bazel test --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-location:ios_location_ui_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2
```

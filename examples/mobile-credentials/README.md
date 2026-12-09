# XRack Credentials

Click **Save sample** to store fixed test data, then **Read credential** to check it. After **Replace sample**, restart the app and read the new value. Click **Remove credential** to delete it. The UI reports the operation status.

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-credentials:android_app
apk="$(cd bazel-bin/examples/mobile-credentials && pwd -P)/android_app.apk"
bazel run //bazel:adb -- -s emulator-5570 install -r "$apk"
bazel run //bazel:adb -- -s emulator-5570 shell am start -W -n \
  dev.xrack.mobile_credentials/dev.xrack.platform.XRackActivity
```

The Android test uses a debug APK on a booted emulator. It checks reads after restart, deletion, and encrypted contents in the persistence file.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-credentials:android_credentials_ui_test \
  --test_arg="--apk=$apk" --test_arg=--serial=emulator-5570
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-credentials:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2
```

Replace the `run` command and target with `test //examples/mobile-credentials:ios_credentials_ui_test` to verify Keychain write, replace, read after restart, and delete. Choose an installed simulator and runtime.

## UI parity

`bazel test //examples/mobile-credentials:parity_test` checks button callbacks and UI state in both Rust AOT and the MLIR interpreter.

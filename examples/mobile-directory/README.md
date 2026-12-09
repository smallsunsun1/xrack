# Directory Notes

This standalone Rust app uses the system folder picker on both platforms. Click **Remember writable folder**, quit and reopen the app, then click **Restore folder** to save and read a report. It writes to `exports/report.txt` in the chosen folder. Saving again reports a name conflict and keeps the original report.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-directory:android_app
apk="$(realpath bazel-bin/examples/mobile-directory/android_app.apk)"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_directory/dev.xrack.platform.XRackActivity
```

The Android test prepares an isolated folder and verifies read-only and read-write access. It also checks duplicate writes and errors after the folder is moved. Replace the emulator serial with the device under test.

```sh
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile/consumer:embedded_android_ui_test \
  --test_arg=--standalone-directory --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk"
```

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-directory:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

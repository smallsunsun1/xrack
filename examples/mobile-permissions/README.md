# Mobile permissions

The page uses `DesktopWindow::observe_permission` for camera and microphone authorization. Use **Open app settings** to change access. The page refreshes when the app returns. **Check access** queries permission on demand, while **Request camera** and **Request microphone** open system prompts. **Open XRack website** uses the default browser. Start the media session after receiving `PermissionStatus::Granted`.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-permissions:android_app
apk="$(cd bazel-bin/examples/mobile-permissions && pwd -P)/android_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  //examples/mobile-permissions:android_permissions_ui_test
```

The Android test denies camera access in the system dialog, then grants access in Settings while the app is in the background. It verifies that the same process refreshes on return, and also covers microphone access and a cold start after revocation. The test uses the ADB binary supplied by Bazel.

```sh
bazel run --config=ios-sim //examples/mobile-permissions:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
bazel test --config=ios-sim //examples/mobile-permissions:ios_permissions_ui_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2
```

The iOS regression checks the system's usage explanation, microphone grants and denials, repeated requests, and status refresh after changing the switch in Settings. On runtimes where Settings opens at its root, the test uses Privacy & Security → Microphone and identifies the app by bundle ID. [Shared permission declarations](capabilities.bzl) generate the platform metadata. `//examples/mobile-permissions:parity_test` compares callbacks, status labels and disabled states across Rust AOT and the interpreter.

With Xcode 27.2, use the iOS 27.2 runtime for the XCTest. On the iOS 18.2 runtime, closing the system dialog has triggered an XCTest logging callback crash. Launch the sample directly to check authorization on the older runtime.

# Camera and photo library

**Take photo** opens the system camera. **Choose photos** imports up to three photos. **Save to Files** exports the current photo, and **Save to Photos** copies the selection into the photo library. If saving multiple photos stops with an error, the UI shows how many succeeded. Canceling capture, selection, or export preserves the previous selection.

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-camera:android_camera
apk="$(cd bazel-bin/examples/mobile-camera && pwd -P)/android_camera.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_camera/dev.xrack.platform.XRackActivity
```

The Android example delegates capture to the system camera, so the default manifest does not declare `CAMERA`. The camera writes the full-size image to a temporary URI. [Android camera intent](https://developer.android.com/guide/components/intents-common#Camera)

Run `//examples/mobile-camera:android_gallery_test` on a dedicated emulator to verify capture, saving, and reading the JPEG back. Pass `--test_arg=--apk="$apk"` and `--test_arg=--serial=emulator-5570`.

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-camera:ios_camera \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

On iOS, XRack checks camera availability at runtime and presents the system camera through UIKit. The app declares its purpose in `NSCameraUsageDescription` in Info.plist. Use `bazel build --config=ios-device-check //examples/mobile-camera:ios_camera_device_binary` to verify ARM64 device linking. [UIKit camera availability](https://developer.apple.com/documentation/uikit/uiimagepickercontroller/issourcetypeavailable%28_%3A%29) · [iOS device packaging](../../docs/mobile.md#ios)

Run `bazel test --config=ios-sim //examples/mobile-camera:ios_gallery_test` to verify permission denial and reading a saved photo through the system picker. It starts a dedicated simulator and injects a synthetic image. Use the iPhone Duo simulator with the iOS 27.2 runtime for the permission sheet test.

`bazel test //examples/mobile-camera:parity_test` compares AOT and interpreter button state and the capture, picker, export, and photo library callbacks. [Camera API](../../docs/desktop.md#capture-photos-on-mobile) · [Photo library API](../../docs/desktop.md#save-to-the-system-photo-library)

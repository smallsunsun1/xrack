# XRack 相机与相册示例

**Take photo** 打开系统相机。**Choose photos** 从系统相册导入最多三张图片。**Save to Files** 保存当前的照片。iOS 和 Android 的多图导出都使用目录选择器。Android 导出单张时可指定文件名。取消拍摄、选图或保存后，原来的选择仍可导出。

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-camera:android_camera
apk="$(cd bazel-bin/examples/mobile-camera && pwd -P)/android_camera.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_camera/dev.xrack.platform.XRackActivity
```

Android 示例使用系统相机代拍，默认 Manifest 无需声明 `CAMERA`。系统相机通过临时 URI 写入原尺寸照片。[Android 相机 Intent](https://developer.android.com/guide/components/intents-common#Camera)

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-camera:ios_camera \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

iOS 在运行时检查相机可用性，可用时由 UIKit 打开系统相机界面。应用通过 Info.plist 的 `NSCameraUsageDescription` 说明相机用途。`bazel build --config=ios-device-check //examples/mobile-camera:ios_camera_device_binary` 可检查 arm64 真机可执行文件的链接。[UIKit 相机可用性](https://developer.apple.com/documentation/uikit/uiimagepickercontroller/issourcetypeavailable%28_%3A%29) · [iOS 真机打包](../../docs/mobile.md#ios)

`bazel test //examples/mobile-camera:parity_test` 对照 AOT 与解释器的按钮状态和拍照、选图、导出回调。[拍照 API](../../docs/desktop.md#移动端拍照) · [选图 API](../../docs/desktop.md#android-和-ios-相册选图)

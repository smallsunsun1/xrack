# XRack 相机与相册示例

**Take photo** 打开系统相机。**Choose photos** 从系统相册导入最多三张图片。**Save to Files** 导出当前照片。**Save to Photos** 把当前图片复制到系统相册。多图保存逐张进行，遇到错误时界面会显示已经保存的数量。取消拍摄、选图或文件导出后，原来的选择仍可继续使用。

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-camera:android_camera
apk="$(cd bazel-bin/examples/mobile-camera && pwd -P)/android_camera.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- install -r "$apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_camera/dev.xrack.platform.XRackActivity
```

Android 示例使用系统相机代拍，默认 Manifest 无需声明 `CAMERA`。系统相机通过临时 URI 写入原尺寸照片。[Android 相机 Intent](https://developer.android.com/guide/components/intents-common#Camera)

可在专用 Android 模拟器用 `//examples/mobile-camera:android_gallery_test` 验证系统相机、保存和读回 JPEG。传入 `--test_arg=--apk="$apk"` 与 `--test_arg=--serial=emulator-5570`。

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-camera:ios_camera \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

iOS 在运行时检查相机可用性，可用时由 UIKit 打开系统相机界面。应用通过 Info.plist 的 `NSCameraUsageDescription` 说明相机用途。`bazel build --config=ios-device-check //examples/mobile-camera:ios_camera_device_binary` 可检查 arm64 真机可执行文件的链接。[UIKit 相机可用性](https://developer.apple.com/documentation/uikit/uiimagepickercontroller/issourcetypeavailable%28_%3A%29) · [iOS 真机打包](../../docs/mobile.md#ios)

iOS 用 `bazel test --config=ios-sim //examples/mobile-camera:ios_gallery_test` 验证拒绝授权和保存后可从系统选择器读回。测试启动专用模拟器并注入一张合成图片，无需相机。权限弹窗测试建议选择 iPhone Duo 的 iOS 27.2 模拟器运行时。

`bazel test //examples/mobile-camera:parity_test` 对照 AOT 与解释器的按钮状态，以及拍照、选图、导出和保存到相册的回调。[拍照 API](../../docs/desktop.md#移动端拍照) · [保存到系统相册 API](../../docs/desktop.md#保存到系统相册)

# XRack 移动端权限示例

**Check access** 查询相机与麦克风授权，**Request camera** 和 **Request microphone** 向系统请求授权。用户可以点 **Open app settings** 在系统设置里修改授权，返回后用 **Check access** 重新查询。**Open XRack website** 由默认浏览器打开项目网站。实际使用时在获得 `PermissionStatus::Granted` 后再启动所需的媒体会话。

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-permissions:android_app
apk="$(cd bazel-bin/examples/mobile-permissions && pwd -P)/android_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  //examples/mobile-permissions:android_permissions_ui_test
```

Android 测试通过系统弹窗拒绝相机、进入应用设置再返回、授予麦克风，然后撤销示例应用的麦克风权限。测试使用 Bazel 下载的 ADB。

```sh
bazel run --config=ios-sim //examples/mobile-permissions:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
bazel test --config=ios-sim //examples/mobile-permissions:ios_permissions_ui_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2
```

iOS 回归覆盖麦克风授权和拒绝、重复请求，以及打开系统设置后返回查看授权。应用通过自己的 Android Manifest 和 iOS Info.plist 声明权限。`//examples/mobile-permissions:parity_test` 验证同一份界面在 AOT 和解释器下的回调、状态标签和禁用状态一致。

在 Xcode 27.2 下，权限的 XCTest 回归使用 iOS 27.2 运行时。iOS 18.2 运行时在关闭系统权限弹窗后曾触发 XCTest 日志回调崩溃，可直接运行示例手动检查旧版本上的授权流程。

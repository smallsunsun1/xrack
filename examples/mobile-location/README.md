# XRack Location

页面会显示系统授予的大致或精确位置权限。点击 **Open location settings** 修改授权，回到应用后精度标签会自动刷新。

点 **Request location access** 请求使用期间的定位权限，再点 **Get location** 读取一次。点 **Track location** 连续更新坐标和水平精度，点 **Stop tracking** 或切出应用可结束追踪。

## Android

```sh
bazel build --config=android --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-location:android_app
bazel run //bazel:adb -- -s emulator-5570 install -r \
  "$(pwd)/bazel-bin/examples/mobile-location/android_app.apk"
bazel run //bazel:adb -- -s emulator-5570 shell am start -W -n \
  dev.xrack.mobile_location/dev.xrack.platform.XRackActivity
```

在 Android 模拟器上点 **Get location** 后，可以注入测试坐标。ADB 参数顺序是经度、纬度。

```sh
bazel run //bazel:adb -- -s emulator-5570 emu geo fix -122.031 37.332
```

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-location:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

用 `xcrun simctl location <UDID> set 37.332,-122.031` 设置测试坐标，结束时用 `xcrun simctl location <UDID> clear` 清除。

## 回归测试

`bazel test //examples/mobile-location:parity_test` 对照验证 Rust AOT 和 MLIR 解释器里的按钮回调、授权和追踪状态、坐标显示。原生 UI 测试使用系统授权面板和模拟坐标，检查连续更新、主动停止，以及切出应用后订阅结束。

Android 测试使用已启动的 API 31 或更新版本的测试模拟器，覆盖精确定位和仅大致定位两种授权。测试期间会启用系统模拟定位源，结束时移除。先按上文构建 APK，再保存产物的实际路径，避免后续宿主平台构建改变 `bazel-bin` 指向。

```sh
apk="$(cd bazel-bin/examples/mobile-location && pwd -P)/android_app.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-location:android_location_ui_test \
  --test_arg="--apk=$apk" --test_arg=--serial=emulator-5570
```

iOS 用 XCTest 验证拒绝、允许使用期间访问和单次定位。选择与 Xcode 匹配的模拟器运行时。下例使用 Xcode 27.2 和 iOS 27.2。用 Xcode 27.2 在 iOS 18.2 上运行 XCTest 时，授权面板关闭后可能触发系统日志回调崩溃。可以按上文在 iOS 18.2 上直接启动示例并注入坐标验证。[Apple 模拟定位文档](https://developer.apple.com/documentation/xcode/simulating-location-in-tests) · [Chromium 记录的 XCTest 日志回调崩溃](https://chromium.googlesource.com/chromium/src/+/0a50e97c47f570ed9a414dedbe89e4f58b2885f5)

```sh
bazel test --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-location:ios_location_ui_test \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone Duo" \
  --@rules_apple//apple/build_settings:ios_simulator_version=27.2
```

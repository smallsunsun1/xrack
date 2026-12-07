# XRack 移动端系统栏

示例复用嵌入 SDK 的 `SystemBarsConsumer`。切换明暗主题会更新状态栏图标，点 **Enter immersive mode** 可进入沉浸模式，点 **Show system bars** 恢复。Android 第一次进入沉浸模式时，系统可能显示全屏手势引导。

Android 会隐藏状态栏和导航栏，边缘滑动可临时显示。iOS 隐藏状态栏，并请求 UIKit 自动隐藏 Home 指示条。布局继续使用原生窗口提供的安全区。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-system-bars:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-system-bars && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-system-bars:android_bars_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

可手动启动 `dev.xrack.mobile_system_bars/dev.xrack.platform.XRackActivity`，或给 SDK 示例的 `.EmbeddedActivity` 传入 `--ez xrack-system-bars true`。设备回归在专用 Android 36 模拟器上检查实际系统栏的图标样式、隐藏和恢复，以及界面的安全区位置。

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-system-bars:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

SwiftPM 消费示例用 `--system-bars` 打开相同界面。Xcode 消费项目的 `testEmbeddedSystemBarsUseTheOwningController` 会核对 UIKit 的状态栏可见性和实际样式。

[Rust 窗口接口](../../docs/desktop.md#移动端系统栏) · [嵌入 SDK 接口](../../docs/mobile-sdk.md#移动端系统栏)

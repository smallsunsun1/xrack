# XRack 移动端系统外观

这个独立 Rust 应用复用 SDK 示例的 `AppearanceConsumer`。在 Android 14 和更新版本上放大系统字体，可以比较 **Small type** 和 **Large type** 的不同放大比例。切换应用语言为阿拉伯语后，**System direction** 从右侧开始排列，**Explicit left to right** 保留从左侧排列。系统禁用动画时，点 **Change width** 后色条直接到达最终宽度。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-appearance:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-appearance && pwd -P)/android_app.apk"
embedded_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -W \
  -n dev.xrack.mobile_appearance/dev.xrack.platform.XRackActivity
```

在专用的 Android 36 模拟器上运行设备回归。脚本会测试两份 APK，修改后恢复系统的字体和动画设置，并恢复测试应用的语言。

```sh
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-appearance:android_appearance_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$embedded_apk"
```

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-appearance:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

通过模拟器设置调整系统外观和文字大小。SDK 的 Xcode 消费应用也可以用 `--appearance` 打开同一界面。

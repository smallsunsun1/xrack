# XRack 移动网络状态

同一个 `NetworkConsumer` 展示独立 Rust 应用和嵌入 SDK 的默认网络路径、计费提示、低数据模式与样本次数。业务可用这些信息显示离线提示，或在流量受限时推迟后台同步。**Stop monitoring** 关闭观察并保留最后一个样本。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-network:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-network && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-network:android_network_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$sdk_apk"
```

设备回归面向专用 Android 36 模拟器。测试会切换飞行模式、Wi-Fi 和蜂窝数据，结束后恢复原来的开关。手动运行可启动 `dev.xrack.mobile_network/dev.xrack.platform.XRackActivity`，或给 SDK 示例的 `.EmbeddedActivity` 传入 `--ez xrack-network true`。

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-network:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

SwiftPM 消费示例用 `--network` 打开相同的界面。Xcode 的消费项目包含 `testEmbeddedNetworkMonitorStopsOnRequest`。

[Rust 接口](../../docs/desktop.md#移动端网络状态) · [Kotlin 和 Swift 接口](../../docs/mobile-sdk.md#网络状态)

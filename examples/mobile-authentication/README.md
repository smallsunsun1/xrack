# XRack Device Lock

点 **Verify device owner** 打开系统验证。验证通过后显示示例笔记，再点 **Lock note** 可以重新锁定。取消验证或未设置系统锁屏时，笔记保持锁定。独立 Rust 应用和 Kotlin、Swift SDK 验证项目使用同一份 `authentication.xr`。

Rust 应用在 `.xr` 回调中用 `spawn_local` 等待 `DesktopWindow::authenticate_device("解锁私密笔记")`。返回 `DeviceAuthentication::Authenticated` 才进入受保护的流程。`Canceled` 可回到锁定页，`Unavailable` 可提示用户设置系统锁屏。系统调用失败使用 `Err`。应用根据自己的会话规则管理何时重新锁定及如何存储敏感内容。[Rust 示例入口](app.rs) · [Kotlin 和 Swift API](../../docs/mobile-sdk.md#设备认证)

## Android

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-authentication:android_app \
  //bindings/mobile/consumer:android_sdk_consumer
bin="$(bazel info bazel-bin --config=android --config=mobile-sdk)"
bazel test --config=mobile-sdk //examples/mobile-authentication:android_authentication_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--standalone-apk=$bin/examples/mobile-authentication/android_app.apk" \
  --test_arg="--sdk-apk=$bin/bindings/mobile/consumer/android_sdk_consumer.apk"
```

把序列号替换成已启动的测试模拟器。无锁屏时验证不可用状态。对已配置测试 PIN 的临时模拟器可附加 `--test_arg=--pin=<测试 PIN>`，验证系统取消、再次发起、输入 PIN 解锁和重新锁定。

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-authentication:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

可在启用系统认证的测试设备上验证 Face ID、Touch ID 或系统密码。用当前 SDK 版本生成 Xcode 测试项目，例如 `bindings/mobile/verification/make_ios_consumer.py --device-authentication --version 0.13.0 --local-package <解压的SDK> --out <项目目录>`。在同一个模拟器上安装独立示例，再运行 `DeviceAuthenticationUITests`。两条路径都应在系统认证取消或不可用时保留锁定状态，并允许再次发起请求。

在支持 Face ID 的 Simulator 中，从 **Features → Face ID** 启用 **Enrolled**。点 **Verify device owner** 后，从同一菜单选 **Matching Face**，确认界面显示 **Verified**。点 **Lock note** 后，笔记应恢复锁定。[模拟器 Face ID 测试](https://dipinkrishna.com/blog/2026/10/face-id-ios-simulator-command-line/)

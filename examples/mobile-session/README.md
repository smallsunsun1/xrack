# XRack 移动会话恢复

示例复用移动 SDK 的 `RestorationConsumer`。点 **Prepare draft** 后，界面写入包含中文和 emoji 的草稿、添加订单并进入详情页。系统保存的会话快照包含草稿、订单和页面栈。临时计数用于识别两种生命周期：回到原进程时继续计数，恢复到新进程时从零开始。

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_app
apk="$(cd bazel-bin/examples/mobile-session && pwd -P)/android_app.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_session_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk"
```

测试使用专用 Android 模拟器。先回到桌面再返回同一任务，确认进程和临时计数保留。接着让 `am kill` 回收后台进程，再从原任务恢复，核对进程和快照。

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-session:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

将示例装到模拟器后，可用本地 SwiftPM 包生成 XCUITest 消费项目。测试操作的是已安装的独立应用。

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --session-restoration \
  --out /tmp/xrack-session-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

在 `XRackConsumer` scheme 运行 `testStandaloneSceneRecoversStateAfterProcessDeath`。测试先验证现有进程回到前台，再终止已退入后台的应用并重新启动。

[Rust 会话接口](../../docs/desktop.md#移动端会话恢复) · [嵌入 SDK 的页面状态恢复](../../docs/mobile-sdk.md#页面状态恢复)

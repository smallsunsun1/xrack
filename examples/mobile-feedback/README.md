# XRack 移动触觉反馈

示例用同一个 `.xr` 组件发出选择、轻冲击、成功和错误回调。Rust 宿主调用 `DesktopWindow::perform_haptic_feedback(HapticFeedback::Selection)`，请求在窗口所属的事件循环中交给系统。界面显示回调次数和排队结果。真机上的触觉取决于硬件和系统设置。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-feedback:android_app
bazel run //bazel:adb -- install -r bazel-bin/examples/mobile-feedback/android_app.apk
bazel run //bazel:adb -- shell am start -W -n dev.xrack.mobile_feedback/dev.xrack.platform.XRackActivity
```

```sh
bazel run --config=ios-sim //examples/mobile-feedback:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Kotlin 或 Swift 应用可用[移动 SDK 的触觉反馈入口](../../docs/mobile-sdk.md#系统触觉反馈)，在同一个组件回调中发起请求。

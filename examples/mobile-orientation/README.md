# 移动窗口的屏幕方向

`DesktopWindow::set_screen_orientation` 请求当前 Android Activity 或 iOS 场景使用 `ScreenOrientation::Portrait` 或 `ScreenOrientation::Landscape`。页面退出时传入 `ScreenOrientation::System` 恢复原生宿主的旋转策略。调用返回成功表示请求已排入 UI 事件队列。使用实际窗口尺寸布局，系统可以在多窗口或大屏上维持原有方向。[Android 大屏行为](https://developer.android.com/about/versions/16/behavior-changes-16#adaptive-layouts) · [UIKit 场景方向请求](https://developer.apple.com/documentation/uikit/uiwindowscene/requestgeometryupdate(_:errorhandler:))

```sh
bazel build --config=android //examples/mobile-orientation:android_app
apk="$(bazel info --config=android bazel-bin)/examples/mobile-orientation/android_app.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_orientation/dev.xrack.platform.XRackActivity
```

在 iOS 模拟器中运行：

```sh
bazel run --config=ios-sim //examples/mobile-orientation:ios_app
```

在示例中点右下角的 **Presses** 累加次数，再点 **Landscape** 和 **Portrait**。计数会保留，按钮随新视口移到右下角。点 **System rotation** 后，可用设备旋转观察自适应。示例使用同一份 [OrientationConsumer](../../bindings/mobile/consumer/consumer.xr) 生成 Rust AOT 应用，也由 Android 和 iOS SDK 测试通过解释器加载。

使用 Android 或 iOS SDK 嵌入时，参见 [宿主方向接口](../../docs/mobile-sdk.md#屏幕方向)。

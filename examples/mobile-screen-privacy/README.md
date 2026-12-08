# 移动端屏幕隐私

示例中的按钮通过 `.xr` 回调切换 `DesktopWindow::set_screen_privacy_enabled`。品红色区域代表待保护内容。Android 启用后可用系统截图对照启用前后的窗口像素。iOS 可以启用后打开应用切换器，再回到应用检查页面恢复。开启屏幕录制或镜像时，UIKit 的捕获状态也会触发遮罩。

```sh
bazel build --config=android //examples/mobile-screen-privacy:android_app
bazel run //bazel:adb -- install -r bazel-bin/examples/mobile-screen-privacy/android_app.apk
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_screen_privacy/dev.xrack.platform.XRackActivity

bazel run --config=ios-sim //examples/mobile-screen-privacy:ios_app
```

嵌入式 SDK 也可开启保护。Android 宿主用 `XRackScreenPrivacy.protect(window)`，iOS 宿主用 `XRackView.setScreenPrivacyEnabled(true)`。[系统行为和适用范围](../../docs/mobile-sdk.md#屏幕隐私)

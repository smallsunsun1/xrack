# 移动独立窗口帧采样

示例在独立窗口加载 SDK 验证也使用的 `FramePacingConsumer`。点 **Start frame sample**，界面会显示一秒内的 `FrameAnimation` 回调次数。这个计数来自绘制前的动画回调。快速向上扫下方的滚动区域，松手后可看到内容继续移动并显示最终位置。操作结束后点 **Finish capture**，关闭窗口并写出帧报告。

```sh
bazel build --config=android //examples/mobile-frame-pacing:android_app
apk="$(bazel info --config=android bazel-bin)/examples/mobile-frame-pacing/android_app.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_frame_pacing/dev.xrack.platform.XRackActivity
```

在 iOS 上运行示例或自动验证回调：

```sh
bazel run --config=ios-sim //examples/mobile-frame-pacing:ios_app
bazel test --config=ios-sim //examples/mobile-frame-pacing:ios_frame_pacing_test
```


## 查看帧报告

Android 示例将报告写到应用外部文件目录的 `xrack-frame-profile` 下。可以从设备上拉取：

```sh
bazel run //bazel:adb -- pull /sdcard/Android/data/dev.xrack.mobile_frame_pacing/files/xrack-frame-profile .tools/mobile-frame-profile
```

iOS 示例将报告写到应用容器内的 `Documents/xrack-frame-profile` 下。模拟器上可用 `xcrun simctl get_app_container <设备 UUID> dev.xrack.mobile-frame-pacing data` 找到该容器。

窗口报告记录实际提交的画面。示例中的动画回调计数也包含只推进时钟、画面无需更新的回调。分析布局、纹理获取和绘制耗时的用法见[帧性能分析](../../docs/testing.md#帧性能分析)。

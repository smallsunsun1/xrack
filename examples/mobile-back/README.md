# 系统返回手势

这个 Rust 示例和 Android SDK 消费者加载同一个 `BackConsumer`。进入 **Open details** 后从屏幕边缘拖动，可以观察当前内容移动。拖回边缘会取消，松手完成时会执行离页守卫。点 **Allow leaving** 后才能回到根页。

默认 Android 应用模板启用系统预测返回。使用自定义 Manifest 时，可以在 `XRackActivity` 上设置 `android:enableOnBackInvokedCallback="true"`。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-back:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(realpath bazel-bin/examples/mobile-back/android_app.apk)"
embedded_apk="$(realpath bazel-bin/bindings/mobile/consumer/android_sdk_consumer.apk)"
bazel run --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-back:android_back_test -- \
  --serial=emulator-5570 --apk="$apk" --embedded-apk="$embedded_apk"
```

设备用例使用 Android 14 或更新版本的专用模拟器，通过模拟器控制台注入带有拖动阶段的触摸事件，并在测试结束时恢复导航模式。

在 iPhone 16 Pro 模拟器上，可把 Bazel 构建的 `//examples/mobile-back:ios_app` 交给 [iOS HID 测试驱动](../ios/README.md#测试)，使用 `--stack-edge-feedback` 检查拖动中的像素、取消后的画面和离页守卫。

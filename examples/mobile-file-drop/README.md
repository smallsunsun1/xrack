# XRack 系统文件拖放

这个示例使用 `DropArea { accept-files: true; file-extensions: ["txt", "md"]; }` 接收系统拖入的文档。把文件拖到 **Drop text files** 后，界面显示接收批次、文件名和文本开头。Rust AOT 示例与 Kotlin、Swift SDK 的验证项目使用同一份组件。[共用 .xr 界面](../../bindings/mobile/consumer/file_drop.xr)

## Android

下面的测试启动两个独立应用并进入分屏。SDK 消费示例作为文件来源，独立 Rust 应用作为目标。测试覆盖触摸松手位置、混合扩展名拒绝、跨应用文件的内容与顺序，以及目标应用退到后台再回来时重新读取文件。

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-file-drop:android_app \
  //bindings/mobile/consumer:android_sdk_consumer //examples/android:accessibility_probe
bin="$(bazel info bazel-bin --config=android --config=mobile-sdk)"
bazel test --config=mobile-sdk //examples/mobile-file-drop:android_file_drop_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--target-apk=$bin/examples/mobile-file-drop/android_app.apk" \
  --test_arg="--source-apk=$bin/bindings/mobile/consumer/android_sdk_consumer.apk" \
  --test_arg="--probe-apk=$bin/examples/android/accessibility_probe.apk"
```

手动验证时，把两个应用安装到支持分屏的设备。为 SDK 消费示例的 `.EmbeddedActivity` 传入 `--ez xrack-file-drop true`，并从 **Drag two documents** 拖到独立应用的 **Drop text files**。也可以用能通过系统拖放分享文档的其他应用作为来源，例如系统文件管理器。[Android 多窗口拖放](https://developer.android.com/develop/ui/views/touch-and-input/drag-drop/multi-window)

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-file-drop:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

可在支持分屏的 iPad 上把「文件」App 放在一侧，再拖入 `.txt` 或 `.md` 文件。UIKit 宿主接收文件提供方交付的副本。[iPad 文件拖放回归](../ios/README.md#文件拖放)

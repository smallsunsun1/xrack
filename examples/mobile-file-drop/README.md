# Native file drag and drop

This example accepts documents from the system with `DropArea { accept-files: true; file-extensions: ["txt", "md"]; }`. Drag files onto **Drop text files** to see the batch, filenames, and the start of each document. The Rust AOT example and the Kotlin and Swift SDK tests use the [same .xr component](../../bindings/mobile/consumer/file_drop.xr).

## Android

The test below runs the SDK consumer as the file source and the standalone Rust app as the destination in split-screen mode. It checks the touch release position, rejection of mixed file extensions, file contents and order across apps, and reading files again after the destination returns from the background.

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

For a manual check, install both apps on a device that supports split-screen mode. Pass `--ez xrack-file-drop true` to the SDK consumer's `.EmbeddedActivity`. Drag from **Drag two documents** to **Drop text files** in the standalone app. Any app that exports documents through system drag and drop, such as the system file manager, can also act as the source. [Android multi-window drag and drop](https://developer.android.com/develop/ui/views/touch-and-input/drag-drop/multi-window)

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-file-drop:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

On an iPad that supports split-screen mode, open Files alongside the example and drag in a `.txt` or `.md` file. The UIKit host receives a copy from the document provider. [iPad drag and drop test](../ios/guide.zh-CN.md#文件拖放)

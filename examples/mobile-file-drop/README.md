# Native file drag and drop

This example accepts documents from the system with `DropArea { accept-files: true; file-extensions: ["txt", "md"]; }`. Drag files onto **Drop text files** to see the batch, filenames, and the start of each document. The Rust AOT example and the Kotlin and Swift SDK tests use the [same .xr component](../../bindings/mobile/consumer/file_drop.xr).

`android_source` and `ios_source` provide the drag source. The standalone app attaches a named drag area with `DesktopWindow::attach_file_drag(FileDragOptions::new("file-drag-handle", paths))`. It uses `ready().await` to show the region once the copies are prepared. Press and hold **Drag two documents** to let the system deliver copies to the destination. Each batch accepts 1 to 32 files and defaults to a 64 MiB limit, configurable through `max_total_bytes`. [Standalone source](source.rs) · [Embedded SDK](../../docs/mobile-sdk.md#file-drag-and-drop-in-embedded-views)

## Android

The test below runs the SDK consumer as the file source and the standalone Rust app as the destination in split-screen mode. The receiver checks the release point against the latest prepared layout and rechecks the target and file extensions after copying. The test covers release outside the target, mixed file extensions, file contents and order, and reading files again after the destination returns from the background.

```sh
bazel build --config=android --config=mobile-sdk \
  //examples/mobile-file-drop:android_app //examples/mobile-file-drop:android_source \
  //bindings/mobile/consumer:android_sdk_consumer //examples/android:accessibility_probe
bin="$(bazel info bazel-bin --config=android --config=mobile-sdk)"
bazel test --config=mobile-sdk //examples/mobile-file-drop:android_file_drop_ui_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--target-apk=$bin/examples/mobile-file-drop/android_app.apk" \
  --test_arg="--source-apk=$bin/bindings/mobile/consumer/android_sdk_consumer.apk" \
  --test_arg="--probe-apk=$bin/examples/android/accessibility_probe.apk"
```

For a manual check, install both apps on a device that supports split-screen mode. Pass `--ez xrack-file-drag true` to the SDK consumer's `.EmbeddedActivity`. Press and hold **Drag two documents**, then drag to **Drop text files** in the standalone app. You can also use a system file manager as the source. [Android multi-window drag and drop](https://developer.android.com/develop/ui/views/touch-and-input/drag-drop/multi-window)

Pass `--test_arg=--source-mode=sdk` to drag out of the XRack view in the SDK consumer. For the standalone source, use `--test_arg=--source-mode=standalone` and point `--source-apk` at `android_source.apk`. Both test modes check the contents and order of the files received in split-screen mode.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-file-drop:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

On an iPad that supports split-screen mode, open Files alongside the example and drag in a `.txt` or `.md` file. The UIKit host receives a copy from the document provider. [iPad drag and drop test](../ios/guide.zh-CN.md#文件拖放)

Run `//examples/mobile-file-drop:ios_source` with the same simulator options to open the standalone drag source. On an iPad in split-screen mode, hold **Drag two documents**, then release the drag over an app that accepts file drops.

Generate the Swift SDK consumer with `make_ios_consumer.py --file-drop`. Launch it with `--file-drag`, then drag from **Drag two documents** to **Drop text files** to verify UIKit file delivery. [Swift verification tests](../../bindings/mobile/verification/ios/FileDropUITests.swift)

Launch the same consumer with `--swiftui-file-drag` to run the example inside `XRackContent`. After a successful drop, use **Toggle file drag view** twice, then drag the files again. The same component reports **Batches: 2**.

To verify delivery between two apps on iPadOS 18.2, install the Swift SDK consumer, `ios_source`, and `ios_app` on the same iPad or simulator. Launch the Swift app with `--file-drag` first. Use the multitasking menu at the top of an app to open another app in Split View.

- Pair **XRack File Drag** with **XRackConsumer**. Drag from the Rust app into the Swift app.
- Pair **XRackConsumer** with **XRack File Drop**. Drag from the Swift app into the Rust app.

In each pair, hold **Drag two documents** and release over **Drop text files** in the other app. The receiver displays **Batches: 1** and `巡检.TXT: first | next.md: second` on the first successful drop.

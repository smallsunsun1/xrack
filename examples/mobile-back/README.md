# System back gestures

The Rust app and the Kotlin and Swift SDK consumers load the same `BackConsumer`. Choose **Open details**, then drag from the screen edge. The sand-colored details page moves to reveal the blue home page. The button and leave counter above the stack stay in place. Drag back to cancel or finish the gesture to invoke the navigation guard. Select **Allow leaving** to return to the root page.

All three hosts set `page-transition` to 240 ms. Releasing a quarter of the way through a swipe takes 60 ms to return on cancellation or a veto, and 180 ms to finish an accepted pop. Cancellation skips the guard. A rejected pop increments **Leave attempts** once. Both leave the details page active. With reduced motion enabled, the page changes immediately.

Run `bazel test //bindings/mobile/consumer:embedded_parity_test --test_arg=native_back` for Rust AOT and MLIR interpreter coverage. The GPU test compares the first frame after release with the dragged page on both edges. The second fixture, `TabbedBackConsumer`, has independent stacks for two tabs. It changes the inbox color during the gesture, checks that canceling keeps the draft editor focused, then switches tabs before releasing.

The default Android template enables predictive back. In a custom manifest, set `android:enableOnBackInvokedCallback="true"` on `XRackActivity`.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-back:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(realpath bazel-bin/examples/mobile-back/android_app.apk)"
embedded_apk="$(realpath bazel-bin/bindings/mobile/consumer/android_sdk_consumer.apk)"
bazel run --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-back:android_back_test -- \
  --serial=emulator-5570 --apk="$apk" --embedded-apk="$embedded_apk"
```

The device test uses a dedicated Android 14 or later emulator. It injects a drag gesture through the emulator console and restores navigation mode afterward. When using `bazel test`, pass `--test_env=HOME` so the emulator console can authenticate its local ADB client. The test saves screenshots of the two hosts in the Bazel test outputs.

On the iPhone 16 Pro simulator, pass the built `//examples/mobile-back:ios_app` to the [iOS HID test driver](../ios/guide.zh-CN.md#测试). Use `--stack-edge-feedback` to verify pixels during the drag, cancellation, and the navigation guard.

# System back gestures

The Rust app and the Android SDK consumer load the same `BackConsumer`. Choose **Open details**, then drag from the screen edge to see the content follow your gesture. Drag back to cancel or finish the gesture to invoke the navigation guard. Select **Allow leaving** to return to the root page.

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

The device test uses a dedicated Android 14 or later emulator. It injects a drag gesture through the emulator console and restores navigation mode afterward.

On the iPhone 16 Pro simulator, pass the built `//examples/mobile-back:ios_app` to the [iOS HID test driver](../ios/guide.zh-CN.md#测试). Use `--stack-edge-feedback` to verify pixels during the drag, cancellation, and the navigation guard.

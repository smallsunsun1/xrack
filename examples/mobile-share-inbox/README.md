# Android share inbox

Share a note or link with **XRack Share Inbox**. The receiver copies the entire share to private storage while the Android URI grants are valid. The page shows pending items oldest first. **Mark imported** acknowledges the displayed delivery and releases its private copies.

The standalone Rust app and the Kotlin SDK fixture use the same `.xr` page. The test sends mixed content and two attachments with identical names, rejects an oversized share, closes both applications, and checks the saved batches after a cold launch.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-share-inbox:android_app //examples/mobile-documents:sender \
  //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-share-inbox && pwd -P)/android_app.apk"
sender="$(cd bazel-bin/examples/mobile-documents && pwd -P)/sender.apk"
sdk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test //examples/mobile-share-inbox:android_inbox_test --test_output=all \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$apk" \
  --test_arg="--sender-apk=$sender" --test_arg="--sdk-apk=$sdk"
```

[Kotlin inbox API](../../docs/mobile-sdk.md#android-share-inbox) · [Rust inbox API](../../docs/desktop.md#android-share-inbox)

# Receiving documents on mobile

This app registers the `.xrnote` document type. Open a document with the app using the system menu to see its contents and the number of imported batches. The example accepts up to 4 KiB of UTF-8 text per batch. Android can also receive a single document or a group of documents from the system share sheet.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-documents:android_app //examples/mobile-documents:sender \
  //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-documents && pwd -P)/android_app.apk"
sender="$(cd bazel-bin/examples/mobile-documents && pwd -P)/sender.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-documents:android_documents_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--sender-apk=$sender" --test_arg="--embedded-apk=$sdk_apk"
```

The sender grants access to test files through a read-only `ContentProvider`. The test covers opening a document at cold start, receiving two files with the same name while the app is running, and preserving the previous batch when a new batch exceeds the limit.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-documents:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

After installing the app, open a short `.xrnote` document from Files. Generate the verification app using a local SDK built from the same version. Install the standalone app above on the same simulator before running the test.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --document-handoff \
  --out /tmp/xrack-document-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

The Xcode `XRackConsumer` scheme verifies document delivery from another app through the system menu. The default consumer's `testDocumentSDKImportsBatchAndRejectsOverflow` test checks batch copying and error handling in the Swift SDK.

[Rust document receiving API](../../docs/desktop.md#移动端接收文档) · [Embedded SDK API](../../docs/mobile-sdk.md#接收外部文档)


## iOS Share Extension

Generate the SwiftPM consumer with a built XRack iOS package.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py \
  --share-inbox --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-share-inbox
```

Open `XRackConsumer.xcodeproj` and run the app once. In **Files**, open **On My iPhone** → **XRack Share Inbox**, share **XRack Share Fixture**, and select **XRack Share Inbox** from the sharing apps. Tap **Save to inbox**, then open the containing app. Its XRack view shows the imported file. The UI test covers the system share sheet, cold launch, and acknowledgment.

The generated project gives both targets the same simulator App Group. For a device build, register an App Group with your Apple developer team and configure it in both targets' entitlements and `XRackShareInboxGroup` settings.

On Android, the document sample also accepts plain text and mixed shares. `android_documents_test` verifies the combined byte limit, duplicate file names, and a pure text share that launches the app from cold.

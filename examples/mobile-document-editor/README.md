# Edit an original mobile document

The Rust app and the Kotlin and Swift SDK fixtures use the same [editor interface](document.xr). Choose a UTF-8 text document with **Open original**, edit its contents, and choose **Save original**. Relaunch the app and choose **Restore document** to reopen it. **Open read-only** disables editing and saving. **Forget document** removes the saved bookmark.

Open a fixture file if you want to try saving without editing a document you use elsewhere.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-document-editor:android_app \
  //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-document-editor && pwd -P)/android_app.apk"
embedded_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-document-editor:android_ui_test --test_output=all \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$embedded_apk"
```

The test seeds separate files for each app in Downloads. It compares the original provider bytes after saving and verifies bookmarks after killing and relaunching the apps.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-document-editor:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Use `bindings/mobile/verification/make_ios_consumer.py --open-document` to generate the SwiftPM fixture. Install the standalone app and use `bindings/mobile/verification/ios/seed_directory_fixture.py --document-editor` to seed the files in a separate app's sandbox. The `XRackConsumer` scheme runs `OpenDocumentUITests` against both apps.

See the [mobile SDK guide](../../docs/mobile-sdk.md#edit-an-original-document) for API usage.

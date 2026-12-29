# Edit an original mobile document

The Rust app and the Kotlin and Swift SDK fixtures use the same [editor interface](document.xr). Choose a UTF-8 text document with **Open original**, edit its contents, and choose **Save original**. Relaunch the app and choose **Restore document** to reopen it. **Open read-only** disables editing and saving. **Forget document** removes the saved bookmark.

Open a fixture file if you want to try saving without editing a document you use elsewhere.

The Rust, Kotlin and Swift hosts call `replace-draft` when opening, restoring or forgetting a file. The same operation clears the draft. It advances `document-revision` even if both documents contain identical text, retiring pending keyboard edits and the previous selection. Normal typing retains the revision. A canceled picker leaves it alone. Read-only files remain selectable for copying.

Run `bazel test --config=fast-ui //examples/mobile-document-editor:parity_test //tests/mobile:embedded_parity_test` for the host-side checks. See [document input and accessibility](../../docs/testing/document-input.md) for real keyboards and device scenarios.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-document-editor:android_app \
  //tests/mobile:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-document-editor && pwd -P)/android_app.apk"
embedded_apk="$(cd bazel-bin/tests/mobile && pwd -P)/android_sdk_consumer.apk"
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

Use `tests/mobile/ios/make_ios_consumer.py --open-document` to generate the SwiftPM fixture. Install the standalone app and use `tests/mobile/ios/ui_tests/seed_directory_fixture.py --document-editor` to seed the files in a separate app's sandbox. The `XRackConsumer` scheme runs `OpenDocumentUITests` against both apps.

See the [mobile SDK guide](../../docs/mobile-sdk.md#edit-an-original-document) for API usage.

# Document preview

Tap **Preview sample PDF** to open the bundled two-page document or **Preview sample note** to open a plain-text attachment. The standalone app and embedded SDK hosts use the same `preview.xr` page.

On Android, XRack launches the viewer registered for the document type with read-only access to a cache copy. The test uses the AOSP image's built-in text viewer and checks that the sample shows **No compatible document viewer** for PDF on an emulator without a PDF handler.

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-document-preview:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-document-preview && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-document-preview:android_ui_test \
  --test_output=all --test_arg=--serial=emulator-5554 \
  --test_arg="--apk=$apk" --test_arg="--sdk-apk=$sdk_apk"
```

To exercise PDF handoff to [GrapheneOS PDF Viewer](https://github.com/GrapheneOS/PdfViewer), install it as the PDF viewer on the test emulator and add `--test_arg=--pdf-viewer=app.grapheneos.pdfviewer`.

On iOS, Quick Look opens within the application. Tap **Done** to return to the sample.

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-document-preview:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2

python3.11 bindings/mobile/verification/make_ios_consumer.py \
  --document-preview --local-package /path/to/XRackMobile --version 0.13.0 --out /tmp/xrack-document-preview
xcodebuild -project /tmp/xrack-document-preview/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "id=$simulator_id" -parallel-testing-enabled NO \
  -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

Set `TEST_RUNNER_XRACK_TEST_STANDALONE_DOCUMENT_PREVIEW=1` to run the same test against the standalone app installed on that simulator. [Standalone Rust API](../../docs/desktop.md#preview-local-documents-on-android-and-ios) · [SDK APIs](../../docs/mobile-sdk.md#preview-a-local-document)

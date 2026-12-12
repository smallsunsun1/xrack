# PDF printing

Tap **Print sample PDF** to open the platform print panel for a two-page document. Preview the pages, choose a range or cancel. On Android, select **Save as PDF** to save the selected pages with the system file picker. On iOS, the print panel uses AirPrint.

The standalone Rust app and the Kotlin and Swift SDK consumers share the same `print.xr` page. The PDF is bundled with the example.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-print-pdf:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-print-pdf && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-print-pdf:android_ui_test \
  --test_output=all --test_arg=--serial=emulator-5554 \
  --test_arg="--apk=$apk" --test_arg="--sdk-apk=$sdk_apk"
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-print-pdf:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2

python3.11 bindings/mobile/verification/make_ios_consumer.py \
  --pdf-printing --local-package /path/to/XRackMobile --version 0.13.0 --out /tmp/xrack-pdf-printing
xcodebuild -project /tmp/xrack-pdf-printing/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "id=$simulator_id" -parallel-testing-enabled NO \
  -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

Set `TEST_RUNNER_XRACK_TEST_STANDALONE_PDF_PRINTING=1` to run the same test against the standalone app installed on that simulator. [Standalone Rust API](../../docs/desktop.md#print-pdfs-on-android-and-ios) · [SDK APIs](../../docs/mobile-sdk.md#print-a-local-pdf)

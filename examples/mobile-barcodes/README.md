# Scan QR codes and barcodes on mobile

**Scan live** opens the camera and returns the first recognized code. **Cancel** closes the scanner. **Take photo** and **Choose photo** decode a still image. **Read sample** loads a QR code and a Code 128 barcode. **Read blank image** demonstrates the empty result. The iOS simulator uses a CPU-compatible Vision revision for images. Use a physical iPhone or iPad for live scanning.

```sh
bazel run --config=android //examples/mobile-barcodes:android_app
bazel run --config=ios-sim //examples/mobile-barcodes:ios_app
```

Rust opens the scanner with `DesktopWindow::scan_barcode().await`. Kotlin calls `XRackBarcodeReader.scan(activity)` after obtaining CAMERA permission. Swift calls `try await XRackBarcodeReader.scan(from: controller)` and uses the camera purpose string in Info.plist. The app decides what to do with the returned text.

To try the photo picker on an Android emulator, tap **Save sample to Photos** first. On an iOS simulator, seed `assets/codes.png` with `xcrun simctl addmedia`.

Run `bazel test //examples/mobile-barcodes:parity_test` to check the sample's callbacks, busy state, and decoded result display in both the MLIR interpreter and Rust AOT.

For Android camera automation, start a dedicated API 36 emulator with `-camera-back "imagefile:$PWD/examples/mobile-barcodes/assets/emulator-camera.png"`. The fixture places the QR code inside the portrait camera crop. Run `//bindings/mobile/consumer:embedded_android_ui_test` with the SDK APK and either `--test_arg=--barcode-reader` or `--test_arg=--barcode-standalone-apk=/path/to/android_app.apk`. Add `--test_arg=--barcode-camera` to check live scanning and the captured-image path.

To check canceling and reopening the scanner, start the emulator with `-camera-back "imagefile:$PWD/examples/mobile-barcodes/assets/blank.png"` and pass `--test_arg=--barcode-live-fixture=blank`. Use `assets/emulator-code128.png` and `--test_arg=--barcode-live-fixture=code128` to check a rotated one-dimensional barcode.

For the Swift SDK example, create a consumer using a locally built SDK.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py \
  --barcode-reader --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-barcode-reader
```

Open `XRackConsumer.xcodeproj` and run the app. Seed the sample image in the simulator before running `BarcodeReaderUITests`. Install the standalone app on the same simulator to exercise both host paths.

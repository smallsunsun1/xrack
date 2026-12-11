# Read QR codes and barcodes from a photo

The sample decodes an image from the camera or system photo picker. It shows the format and text for each recognized code. **Read sample** loads an image with a QR code and a Code 128 barcode. **Read blank image** demonstrates the empty result. The iOS simulator uses a CPU-compatible Vision revision. Physical iOS devices use Vision's default revision.

```sh
bazel run --config=android //examples/mobile-barcodes:android_app
bazel run --config=ios-sim //examples/mobile-barcodes:ios_app
```

On a device, take a photo and confirm it in the camera. The app reads the completed image. To try the photo picker on an Android emulator, tap **Save sample to Photos** first. On an iOS simulator, seed `assets/codes.png` with `xcrun simctl addmedia`.

Run `bazel test //examples/mobile-barcodes:parity_test` to check the sample's callbacks, busy state, and decoded result display in both the MLIR interpreter and Rust AOT.

For Android camera automation, start a dedicated API 36 emulator with `-camera-back "imagefile:$PWD/examples/mobile-barcodes/assets/emulator-camera.png"`. The fixture places the QR code inside the portrait camera crop. Run `//bindings/mobile/consumer:embedded_android_ui_test` with the SDK APK and either `--test_arg=--barcode-reader` or `--test_arg=--barcode-standalone-apk=/path/to/android_app.apk`. Add `--test_arg=--barcode-camera` to exercise the shutter and validate the result from the captured image.

For the Swift SDK example, create a consumer using a locally built SDK.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py \
  --barcode-reader --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-barcode-reader
```

Open `XRackConsumer.xcodeproj` and run the app. Seed the sample image in the simulator before running `BarcodeReaderUITests`. Install the standalone app on the same simulator to exercise both host paths.

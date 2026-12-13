# Open an order from a link or app shortcut

The [Bazel rules](BUILD.bazel) register an inbox and individual orders. Both the app icon shortcuts and incoming URLs use the generated `app_links::Route`. The [Rust handler](orders.rs) accepts a positive decimal order number and one optional `note`. Unknown destinations and invalid parameters leave the current order and delivery count unchanged.

## Try a link

Install the app, then open a link while the app is closed. Repeat with it in the foreground. Both examples use system URL resolution.

```sh
bazel run //bazel:adb -- -s emulator-5554 shell am start -W \
  -a android.intent.action.VIEW -c android.intent.category.BROWSABLE \
  -d 'dev.xrack.orders://orders/57?note=quick%20review'
xcrun simctl openurl "$simulator_id" 'dev.xrack.orders://orders/57?note=quick%20review'
```

The page displays **Order 57: quick review**. Use `dev.xrack.orders://inbox` to return to all orders. The Live build accepts `dev.xrack.orders.live://orders/57` and `dev.xrack.orders.live://inbox`. Each installed version has its own process and delivery count.

Try **Lock order**, then open the link for order 81. The leave guard keeps order 57 and its delivery count. Unlock the order and open the link again. **View shipment** now shows **Shipment S-81**. Android Back or a swipe from the leading edge on iOS returns to order 81. The [shared UI](../../bindings/mobile/consumer/app_links.xr) uses `navigation.replace("order", id)` to change records, and reads `order.argument` from the covered page while the shipment is active.

## Keep two orders in history

1. Open order 81 and type a note. Press Return to dismiss the keyboard.
2. Tap **Open related order**. Order 57 uses the same page declaration and has a separate editor. Type a different note and press Return.
3. Use Android Back or swipe inward from the leading edge on iOS. Order 81 still has its original note.
4. Open the related order again. The previous visit to order 57 was removed, so its editor starts empty. **Return to order 81** targets that exact entry with `pop-to`.

The [keyed editors](../../docs/controls.md#independent-state-for-repeated-pages) read their initial text from a writable root model. Each edit updates the row for that order. The navigation change handler retires drafts only when their order actually leaves the stack. A lock or a cancelled gesture preserves the model.

## Restore an editing session

With two notes open, change a label while running Live. Check the new label, then return to the prior order. Its note should still be there. The [Rust host](app.rs) also registers a [versioned snapshot](session.rs) at startup. When the OS restores the task or scene, the app rebuilds the order history and optional shipment, restores the two drafts, lock and delivery count, then handles any new launch link. Removing the task, force-quitting the app or losing the Live cache can start a fresh session.

The sample allows up to 2,048 grapheme clusters per note and uses synthetic order data. Keep the total snapshot within the [64 KiB session limit](../../docs/mobile.md#restore-open-pages-and-drafts). Save durable business records separately. The example leaves keyboard focus, uncommitted composition text and pending shortcut operations out of the snapshot.

Run `bazel test //examples/mobile-quick-actions:session_test //examples/mobile-quick-actions:live_session_test` for the same Rust host checks in both modes.

Launch Live with the appropriate command. Keep the runner open to reload edits to `bindings/mobile/consumer/app_links.xr`.

```sh
bazel run //bazel:run_android -- //examples/mobile-quick-actions:android_app_live --live \
  --device emulator-5554 --watch-path bindings/mobile/consumer/app_links.xr
bazel run //bazel:run_ios -- //examples/mobile-quick-actions:ios_app_live --live \
  --device "$simulator_id" --watch-path bindings/mobile/consumer/app_links.xr
```

Run `bazel test //examples/mobile-quick-actions:link_test //examples/mobile-quick-actions:link_metadata_test //bazel:mobile_links_test` for host tests. The separate `web` fixture uses example domains and test signing identifiers. Inspect `bazel build //examples/mobile-quick-actions:web_link_associations` and follow [HTTPS deployment](../../docs/mobile.md#https-links-and-website-files) with your own domain and public signing information.

## Test both installed versions

The device test installs both builds on a dedicated emulator or simulator, stops their processes, and opens the links without specifying the destination app. Start in portrait with the software keyboard enabled. The test rotates the device while editing order 81 and enters a different note on order 57. It reloads the Live bundle in place and checks the process ID. For both versions it backgrounds the app, ends the background process, resumes the saved task or scene in a different process and checks both notes across Back. It also checks the leave guard, shipment navigation, decoded URL, delivery count and process ID after returning from the Home Screen. Run these commands from the repository root. Use absolute paths for the packages and the Live bundle.

```sh
bazel build --config=android //examples/mobile-quick-actions:android_app \
  //examples/mobile-quick-actions:android_app_live //examples/mobile-quick-actions:app_live_bundle
out="$(cd bazel-bin/examples/mobile-quick-actions && pwd -P)"
bazel test --test_timeout=420 //tools:mobile_link_device_test --test_arg=--serial=emulator-5554 \
  --test_arg="--package=$out/android_app.apk" --test_arg="--live-package=$out/android_app_live.apk" \
  --test_arg="--bundle=$out/app_live_bundle.tar"
```

For iOS, build `ios_app` and `ios_app_live` with `--config=ios-sim`. Pass the two IPA paths and the same bundle to the test. Replace `--serial` with `--udid`, `--idb-python`, `--idb-companion` and optionally `--idb-site-packages` for the simulator driver.

## Publish shortcuts

Tap **Publish shortcuts**, go to the Home Screen, and long-press the **XRack Orders** icon. Choose **Review order 42** to open an order. Return to the Home Screen and choose **Review order 43** to change the order in the existing app. **Remove shortcuts** clears both entries. The order summary and delivery count come from the same [`.xr` file](../../bindings/mobile/consumer/app_links.xr) in Rust AOT and the Android and iOS SDK consumers.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-quick-actions:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-quick-actions && pwd -P)/android_app.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bazel:adb -- -s emulator-5554 install -r "$apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-quick-actions:android_ui_test --test_output=all \
  --test_arg=--serial=emulator-5554 --test_arg="--apk=$apk" --test_arg="--sdk-apk=$sdk_apk"
```

## iOS

```sh
bazel run --config=ios-sim --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-quick-actions:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Generate a separate Xcode project against a locally staged SwiftPM SDK. Its app icon is **XRack SDK Orders**.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py \
  --app-shortcuts --local-package /path/to/XRackMobile --version 0.13.0 \
  --out /tmp/xrack-orders
xcodebuild -project /tmp/xrack-orders/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "platform=iOS Simulator,name=iPhone 16 Pro,OS=18.2" \
  -parallel-testing-enabled NO -skipPackagePluginValidation CODE_SIGN_IDENTITY=- test
```

To include the standalone app in the same test run, install its Bazel build on that simulator and set `TEST_RUNNER_XRACK_TEST_STANDALONE_SHORTCUTS=1` when running `xcodebuild`.

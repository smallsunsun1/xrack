# Mobile session restoration

This example reuses the SDK's `RestorationConsumer`. **Prepare draft** writes a draft with Chinese text and emoji, adds an order, and opens its detail page. **Clear draft** clears the draft and orders, returns to the home page, and increments the saved count. The snapshot contains the draft, saved count, orders, and page stack. The transient counter remains in the live process and starts from zero after restoration into a new process.

Try **Prepare draft** directly from Home, then **Back from details**. Next, choose **Order history** before **Prepare draft**. This saves `["home", "history", "details"]` and the matching arguments `["", "all", "42"]`. After process recreation, the details page still shows **Order ID: 42** and Back returns to History. The page restores the path and arguments together with `reset-to`. Older snapshots containing only the path use empty arguments. [Shared UI](../../bindings/mobile/consumer/consumer.xr) · [StackView state](../../docs/controls.md#page-arguments)

If a page was removed in an app update, the sample keeps the recovered draft and orders and opens Home. The next save captures the corrected path. Run `bazel test //examples/mobile-session:session_test` to check older paths, multiple orders on one page, missing routes and duplicate entries, unsupported versions, and malformed snapshots.

To test reading position, open **Order history**, tap **Jump to order 40**, then **Prepare draft**. The first row is partly visible. Background the app and let the system recreate the process. Tap **Back from details** to return to the same point. The sample links the archive's `content-y` to `history-y` and saves this length with the path. Older snapshots start at the top. For a live feed where rows can move, the separate `StackReadingConsumer` test covers `preserve-scroll-anchor` during an insertion. [Virtual view behavior](../../docs/models.md#scrolling-lists-and-grids)

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-session && pwd -P)/android_app.apk"
embedded="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_session_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile/consumer:embedded_android_ui_test --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$embedded" --test_arg=--restoration
```

Use a dedicated Android emulator. The test returns to the same task after backgrounding, then restores the original draft in a new process. It also cold-starts from `xrack-session://home`. The link handler reads the restored draft while opening the home page, and the final restart verifies the cleared snapshot.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-session:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

After installing the example on the simulator, generate the XCTest consumer from a local SwiftPM package. The test drives the installed standalone app.

```sh
python3 bindings/mobile/verification/make_ios_consumer.py --session-restoration \
  --out /tmp/xrack-session-consumer --local-package /path/to/XRackMobile --version X.Y.Z
```

Run `testStandaloneSceneRecoversStateAfterProcessDeath` in the `XRackConsumer` scheme. It checks live resume, process recreation, and a cold launch through `xrack-session://home`. The last restart verifies the cleared draft.

For the embedded Swift SDK, generate a second project with the same command, omitting `--session-restoration` and choosing a different output directory. In that project run `ConsumerUITests.testSavedSceneRestoresDraftAndStackInANewProcess` and `ConsumerUITests.testLiveSceneResumesWithExistingComponent`.

[Rust session API](../../docs/desktop.md#移动端会话恢复) · [Embedded view restoration](../../docs/mobile-sdk.md#页面状态恢复)

## Field library

The [Field library](library.xr) shows how to keep a separate reading position per page while the app is running. Scroll down in **Coast**, swipe left to **Forest**, and scroll to a different position. Choose **Move first** to move Forest to the first slot. Use the tabs to switch between the two shelves. Both should reopen at their own reading positions. The layout picker lets you repeat this with `SwipeView`, `TabWidget`, or `StackLayout`.

Each shelf uses a virtual `ListView` with 112-pixel rows. Drag slowly toward a shelf you have already visited. Its preview shows the same articles and scroll position you will see after releasing your finger. The bottom tab changes only when the swipe commits.

Tap the selected shelf again to return to the top. The example handles `tab-reselected(index)` on the bottom `TabBar` and the headers of the `TabWidget`. Both call `root.scroll-to-top()` so that only the current reading list moves. Switch back to another shelf to verify its position. Remove the handler if a second tap should leave the list alone.

Two identities matter here. The example links `current-value` to the selected shelf and uses `Model.move` to preserve the shelf's identity. Removing and inserting a shelf creates a fresh page even if it has the same title. Within the shelf, `preserve-scroll-anchor` keeps the first visible article in place when earlier articles are inserted into the same model. For persistence across process recreation, use the explicit snapshot approach above.

The `library_test` target runs the same example through Rust AOT and the MLIR interpreter. It gives Coast 10,000 articles, scrolls 17 logical pixels into Report 5000, and switches to Forest. Two articles arrive at the start of Coast, one while the page is hidden and one while the finger is held midway through the return swipe. The test checks the visible rows and the article's position during the drag and after release.

```sh
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-session:library_test
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-session:android_library //bindings/mobile/consumer:android_sdk_consumer
library_apk="$(cd bazel-bin/examples/mobile-session && pwd -P)/android_library.apk"
sdk_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --repo_env=CARGO_BAZEL_ISOLATED=false //examples/mobile-session:android_library_test \
  --test_arg=--serial=emulator-5570 --test_arg="--apk=$library_apk" --test_arg="--sdk-apk=$sdk_apk"

bazel run --config=ios-sim //examples/mobile-session:ios_library \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

To run the iOS gesture tests, install the Field Library app on the simulator and generate a SwiftPM consumer using the same `.xr` file.

```sh
python3.11 bindings/mobile/verification/make_ios_consumer.py \
  --source examples/mobile-session/library.xr --local-package /path/to/XRackMobile \
  --version 0.13.0 --out /tmp/xrack-field-library
xcodebuild -project /tmp/xrack-field-library/XRackConsumer.xcodeproj -scheme XRackConsumer \
  -destination "id=$simulator_id" -parallel-testing-enabled NO -skipPackagePluginValidation \
  -only-testing:XRackConsumerUITests/ConsumerUITests/testStandaloneLibraryKeepsReadingPositions \
  -only-testing:XRackConsumerUITests/ConsumerUITests/testSwiftSDKLibraryKeepsReadingPositions \
  CODE_SIGN_IDENTITY=- test
```

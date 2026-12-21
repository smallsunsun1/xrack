# Mobile window orientation

`DesktopWindow::set_screen_orientation` requests `ScreenOrientation::Portrait` or `ScreenOrientation::Landscape` for the current Android Activity or iOS scene. Pass `ScreenOrientation::System` when leaving the page to restore the host policy. Success means the request was queued on the UI event loop. Lay out against the actual window size because the system can keep its current orientation in multi-window mode or on large screens. [Android large screens](https://developer.android.com/about/versions/16/behavior-changes-16#adaptive-layouts) · [UIKit scene geometry requests](https://developer.apple.com/documentation/uikit/uiwindowscene/requestgeometryupdate(_:errorhandler:))

```sh
bazel build --config=android //examples/mobile-orientation:android_app
apk="$(bazel info --config=android bazel-bin)/examples/mobile-orientation/android_app.apk"
bazel run //bazel:adb -- install -r "$apk"
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_orientation/dev.xrack.platform.XRackActivity
```

Run on the iOS simulator.

```sh
bazel run --config=ios-sim //examples/mobile-orientation:ios_app
```

Click **Presses** in the bottom-right corner, then switch between **Landscape** and **Portrait**. The count is preserved and the button moves to the bottom-right corner of the new viewport. Choose **System rotation** to try rotating the device. The standalone AOT app and the Android and iOS interpreter SDK tests use the same [OrientationConsumer](../../examples/mobile-shared/consumer.xr).

For an embedded application, see the [Android and iOS host orientation APIs](../../docs/mobile-sdk.md#screen-orientation).

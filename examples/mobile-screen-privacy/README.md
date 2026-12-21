# Mobile screen privacy

The sample's `.xr` callback toggles `DesktopWindow::set_screen_privacy_enabled`. The magenta area represents protected content. On Android, compare screenshots with protection on and off. On iOS, enable protection, open the app switcher, then return to check that the app is visible again. UIKit capture state also triggers the cover when the screen is recorded or mirrored.

```sh
bazel build --config=android //examples/mobile-screen-privacy:android_app
bazel run //bazel:adb -- install -r bazel-bin/examples/mobile-screen-privacy/android_app.apk
bazel run //bazel:adb -- shell am start -n dev.xrack.mobile_screen_privacy/dev.xrack.platform.XRackActivity

bazel run --config=ios-sim //examples/mobile-screen-privacy:ios_app
```

Embedded SDK apps can also request protection. Android hosts use `XRackScreenPrivacy.protect(window)`, and iOS hosts use `XRackView.setScreenPrivacyEnabled(true)`. [Platform behavior and scope](../../docs/mobile-sdk.md#screen-privacy)

# Refresh on return

The page reads `Window.application-state` and marks itself for a refresh when its host goes into the background. The `application-state-changed` handler consumes the pending refresh on return to the foreground. Temporary loss of input, such as when an Android dialog opens, leaves the refresh count unchanged.

```sh
bazel build --config=android //examples/mobile-lifecycle:android_app
bazel run --config=ios-sim //examples/mobile-lifecycle:simulator \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Open the app, go to the home screen, and reopen it. **Page refreshes** increases once. The same page is mounted in the Kotlin and Swift SDK fixtures, where the native lifecycle observer appears alongside the state reported to `.xr`.

`//examples/mobile-lifecycle:parity_test` verifies generated Rust, direct interpretation, and reloading. The Android device target accepts the built APK and emulator serial with `--test_arg=--apk` and `--test_arg=--serial`. On iOS, install the standalone app before running `ConsumerUITests.testStandalonePageRefreshesAfterReturningFromBackground`. [Window lifecycle API](../../docs/language.md#application-lifecycle)

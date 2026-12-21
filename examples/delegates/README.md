# Mail row actions

Swipe a short distance to reveal **Pin** or **Archive**. A longer swipe submits the corresponding action on release with `full-swiped(side)`. The buttons and the swipe invoke the same row callbacks.

```sh
bazel run //examples/delegates:delegates -- --full-swipe
bazel run --config=ios-sim //examples/delegates:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
bazel build --config=android //examples/delegates:android_app
```

Run `//examples/delegates:full_swipe_parity_test` for the AOT and interpreter cases. The Android UI test accepts the built APK and an emulator serial through `--apk` and `--serial`. The iOS `ConsumerUITests.testStandaloneMailRevealsShortSwipesAndRunsFullSwipes` uses the installed `dev.xrack.mobile-swipe` simulator app.

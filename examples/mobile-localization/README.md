# Mobile app localization

This example bundles English and French Fluent resources for both the standalone app and the embedded SDK view. It selects the first supported language from the system's preference list. The screen shows the startup language, current language, and localized numbers. **Use English** overrides the locale and **Follow system** restores the system preference. The **Add item** count survives language changes.

## Android

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-localization:android_app //bindings/mobile/consumer:android_sdk_consumer
apk="$(cd bazel-bin/examples/mobile-localization && pwd -P)/android_app.apk"
embedded_apk="$(cd bazel-bin/bindings/mobile/consumer && pwd -P)/android_sdk_consumer.apk"
bazel test --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //examples/mobile-localization:android_localization_test \
  --test_arg=--serial=emulator-5570 \
  --test_arg="--apk=$apk" --test_arg="--embedded-apk=$embedded_apk"
```

Use a dedicated Android 13 or later emulator for the device regression. The test restores the app's original language. To run the embedded example directly, launch `dev.xrack.sdk.consumer/.EmbeddedActivity` with `--ez xrack-locales true`.

## iOS

```sh
bazel run --config=ios-sim //examples/mobile-localization:ios_app \
  --@rules_apple//apple/build_settings:ios_simulator_device="iPhone 16 Pro" \
  --@rules_apple//apple/build_settings:ios_simulator_version=18.2
```

Change the app language in Settings or select French in the Xcode Run scheme. Generate the Xcode SDK consumer with `make_ios_consumer.py --localization`. Launch with `--locales` or run the generated XCUITest from the `XRackConsumer` scheme.

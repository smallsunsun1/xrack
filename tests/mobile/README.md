# Mobile SDK consumers

These projects exercise XRack as an application dependency. The [SDK](../../bindings/sdk/README.md) can be assembled without building the test applications.

| Directory | Purpose |
| --- | --- |
| [fixtures](fixtures) | Test-only screens, browser fixtures and the [packaged SDK UI](fixtures/sdk_ui) |
| [android/consumer](android/consumer) | Kotlin test activities, manifest and [UI automation](android/consumer/embedded_android_ui_test.py) for the Bazel APK |
| [android/gradle](android/gradle) and [android/compose](android/compose) | Independent Gradle consumers of Maven artifacts |
| [ios/consumer](ios/consumer) and [ios/ui_tests](ios/ui_tests) | Apps, extensions, XCTest cases and fixture setup scripts used by the [Xcode project generator](ios/make_ios_consumer.py) |

The Android, Swift and Rust hosts reuse [shared mobile screens](../../examples/mobile-shared/README.md) and [localization assets](../../examples/mobile-localization/localized_ui) directly from the examples.

Run the shared tests from the repository root. The embedded tests require a local graphics adapter.

```sh
bazel test //tests/mobile:package_sdk_test //tests/mobile:live_types_test \
  //tests/mobile:composition_host_parity_test //tests/mobile:embedded_parity_test
bazel build --config=android --config=mobile-sdk //tests/mobile:android_sdk_consumer
python3 tests/mobile/ios/make_ios_consumer.py --help
```

Use the [independent project walkthrough](../../docs/mobile-sdk.md) for Gradle and Xcode. The [device checklist](../../docs/mobile-validation.md) maps each scenario to its fixture and test options. Legacy `//bindings/mobile/consumer` test labels forward here. Use `bazel-bin/tests/mobile/android_sdk_consumer.apk` for the default Android build.

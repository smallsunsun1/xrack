# SDK packaging

The build rules here assemble developer tools and native libraries for distribution. Implement platform callbacks in [platforms](../../platforms/README.md) and convert foreign values in [bindings](../README.md). Keep client applications in [tests/mobile](../../tests/mobile/README.md).

| Package | Build or staging entry | What ships |
| --- | --- | --- |
| Android | [Bazel rules](android/android_sdk.bzl), [Gradle script](android/xrack.gradle) | `//bindings/sdk:android_sdk` combines the Kotlin host and the Rust JNI runtime for one ABI. `//bindings/sdk:android_sdk_universal` combines arm64 and x86_64. The Maven bundle contains the AAR, POM, Gradle script and optional sources. |
| iOS | `//bindings/sdk:XRackMobileCore`, [XRackCompile](swift/Plugins/XRackCompile/XRackCompile.swift) | XCFramework with the C ABI for device and simulator. SwiftPM maps [share](../../platforms/ios/share) to `Sources/XRackShareInbox` and the other Swift sources to `Sources/XRackMobile`. Only packages with a compiler include the plugin. |
| C++ | [CMake templates](cpp/cmake), [release tool](../../tools/release/package_cpp_sdk.py) | The installed include tree combines C headers with C++20 wrappers. The SDK also includes a [standalone CMake consumer](../../tests/cpp/consumer). |

Build from the repository root.

```sh
bazel build --config=android --config=mobile-sdk //bindings/sdk:android_sdk
bazel build --config=mobile-sdk //bindings/sdk:XRackMobileCore
bazel test //tests/mobile:package_sdk_test
bazel run //bindings/sdk:package_sdk -- --help
```

The [release workflow](../../.github/workflows/release-mobile-sdk.yml) uses the [packager](package_sdk.py) and the [Maven](android/publish_maven.sh) and [SwiftPM](swift/publish_swift.sh) publishing scripts. See [mobile SDK usage](../../docs/mobile-sdk.md) for the artifact coordinates and verification commands.

The previous `//bindings/mobile` SDK targets forward to `//bindings/sdk`. Use `bazel cquery --output=files` with the same build options to locate outputs. A forwarding label does not create a second archive under the old path.

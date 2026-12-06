# XRack 移动 SDK

移动 SDK 带有已编译的 XRack 解释器和原生宿主。用同一版本的 `xrackc` 将 `.xr` 生成 `.mlir`，再把产物放入应用资源。运行时会按 MLIR 文件所在目录解析资源，相对目录结构应与编译产物一致。

```sh
xrackc --emit mlir screen.xr -o screen.mlir
```

## Android

SDK 支持 Android API 26 及以上的 arm64-v8a 设备。消费项目使用 `compileSdk = 36` 或更高版本，Kotlin 项目使用能读取 Kotlin 2.4 元数据的编译器。解压发布包后，将目录中的 `maven/` 注册为 Gradle Maven 仓库，并保留 Maven Central 与 Google Maven 来解析 Kotlin、协程和 AndroidX 依赖。[Android AAR 发布说明](https://developer.android.com/build/publish-library)

```kotlin
// settings.gradle.kts
dependencyResolutionManagement {
    repositories {
        google()
        mavenCentral()
        maven { url = uri("vendor/xrack-android-sdk/maven") }
    }
}
```

```kotlin
// app/build.gradle.kts
dependencies {
    implementation("dev.xrack:xrack-mobile:0.12.0")
}
```

将 `screen.mlir` 复制到应用私有目录。保留需要的同级资源文件，再用 `XRackSdk.createIntent` 打开模块中的导出组件。组件在 SDK 自带的 Activity 中全屏运行。

```kotlin
val module = File(cacheDir, "screen.mlir")
assets.open("screen.mlir").use { source ->
    module.outputStream().use { output -> source.copyTo(output) }
}
startActivity(XRackSdk.createIntent(this, module, "App"))
```

[Android 消费示例](../bindings/mobile/consumer/MainActivity.kt) 从 AAR 导入宿主。界面的回调和状态可由 `.xr` 驱动。

## iOS

SDK 支持 iOS 18.2 及以上，包含 arm64 真机和 arm64 模拟器二进制。解压 iOS SDK，在 Xcode 中通过 **Add Local Package** 选择 `Package.swift` 所在目录，并添加 `XRackMobile` 产品。Swift 可以使用 `import XRackMobileCore` 调用 [公开 C ABI](../bindings/cpp/include/xrack/host.h)。[Apple XCFramework 包说明](https://developer.apple.com/documentation/xcode/distributing-binary-frameworks-as-swift-packages)

```swift
import XRackMobile

let abiVersion = XRackMobile.abiVersion
```

生成 `.mlir` 时也可用 `xrackc --emit interface screen.xr -o screen.json` 生成接口描述。传给 `xrack_open` 的文件路径、组件名和接口 JSON 由宿主读取。已有 UIKit 应用可通过 `xrack_view_new`、`xrack_view_render` 和对应的输入函数嵌入组件。句柄须遵循头文件约定的线程和释放顺序。

## 构建和发布

在 macOS 上用 Bazel 构建两个 SDK，并编译一个导入 Android AAR 的消费 APK。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile:android_sdk //bindings/mobile/consumer:android_sdk_consumer
android_aar="$(realpath bazel-bin/bindings/mobile/xrack-mobile.aar)"
bazel build --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false //bindings/mobile:XRackMobileCore
framework="$(bazel cquery --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false --output=files \
  //bindings/mobile:XRackMobileCore | grep '\.zip$')"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bindings/mobile:package_sdk -- release \
  --version 0.12.0 --android-aar "$android_aar" --ios-framework "$(realpath "$framework")" \
  --license "$PWD/LICENSE-APACHE" --license "$PWD/LICENSE-MIT" --out "$PWD/.tools/mobile-sdk-release"
```

移动发布与 Cargo 和 VS Code 共用 `v<version>` tag。手动启动 **Release XRack Mobile SDKs** 只生成 Actions 产物。推送匹配工作区版本的主干 tag 时，流程在 Android 消费 APK 与 Swift Package 构建通过后，把两个归档和 SHA-256 校验文件上传到同一个 GitHub Release。[发布工作流](../.github/workflows/release-mobile-sdk.yml)

# XRack 移动 SDK

移动 SDK 带有已编译的 XRack 解释器和原生宿主。Gradle 和 Xcode 可下载与你声明的 SDK 同版本的 `xrackc`，并在构建应用时编译 `.xr`。以下 `X.Y.Z` 是首次发布到各依赖渠道后的 SDK 版本，使用对应的版本号替换。

## Android

SDK 支持 Android API 26 及以上的 arm64-v8a 设备。消费项目使用 `compileSdk = 36` 或更高版本，Kotlin 项目使用能读取 Kotlin 2.4 元数据的编译器。Gradle 项目的 `settings.gradle.kts` 保留 `mavenCentral()` 和 `google()`。解压 GitHub Release 上的 Android 归档后，也可以把归档中的 `maven/` 注册为本地 Maven 仓库。[Android AAR 发布说明](https://developer.android.com/build/publish-library)

```kotlin
// app/build.gradle.kts
val xrackVersion = providers.gradleProperty("xrackVersion").get()
val xrack = "io.github.smallsunsun1:xrack-mobile:$xrackVersion"
val xrackBuild = configurations.detachedConfiguration(
    dependencies.create("$xrack:gradle@gradle")
)
apply(from = xrackBuild.singleFile)

dependencies {
    implementation(xrack)
}
```

在 `gradle.properties` 设置 `xrackVersion=X.Y.Z`，将入口放在 App 模块的 `src/main/xr/main.xr`。Gradle 根据构建机选择编译器，下载该版本的发布归档并校验 SHA-256，再把 `xrack/ui.mlir` 放进 APK 的 assets。可以用 `xrackEntry` 指定同一源码目录下的另一个入口文件，`.xr` 导入仍按相对路径解析。把 MLIR 和运行时需要的资产按相对位置复制到应用私有目录，随后用 `XRackSdk.createIntent` 启动导出的组件。

```kotlin
val module = File(cacheDir, "ui.mlir")
assets.open("xrack/ui.mlir").use { source ->
    module.outputStream().use { output -> source.copyTo(output) }
}
startActivity(XRackSdk.createIntent(this, module, "App"))
```

[独立 Gradle 示例](../bindings/mobile/verification/android) 从发布仓库导入 AAR 和编译脚本。GitHub Actions 用新 Gradle 缓存构建该项目。

## iOS

SDK 支持 iOS 18.2 及以上，包含 arm64 真机和 arm64 模拟器二进制。用 Xcode 16.3（Swift 6.1）或更新版本，在 **Add Package Dependencies** 中输入发布的 SwiftPM 分发仓库地址并选择版本。SwiftPM 按校验值下载 iOS 静态库和 Apple Silicon 宿主用的 `xrackc`。在 Swift 包的 UI target 下添加 `UI/main.xr`，让 Xcode 应用链接该 target 的库产品。

```swift
// Package.swift 中的依赖和 target，替换仓库地址、仓库名及版本。
dependencies: [.package(url: "https://github.com/OWNER/xrack-swift.git", exact: "X.Y.Z")],
targets: [.target(
    name: "AppUI",
    dependencies: [.product(name: "XRackMobile", package: "xrack-swift")],
    exclude: ["UI"],
    plugins: [.plugin(name: "XRackCompile", package: "xrack-swift")]
)]
```

`XRackCompile` 把 `ui.mlir` 和 `ui.json` 加入该 target 的资源包。用 `Bundle.module` 取得资源路径与接口 JSON，传给 `xrack_open`。UIKit 客户端可通过 `xrack_view_new`、`xrack_view_render` 和输入函数嵌入组件。运行时按 MLIR 所在目录读取资源，打包图片时保留相对路径结构。离线使用时可以下载本地 SDK 并用 **Add Local Package**，再用同版本 `xrackc --emit mlir` 和 `--emit interface` 手动生成资源。 [独立 Xcode 示例](../bindings/mobile/verification/make_ios_consumer.py) · [公开 C ABI](../bindings/cpp/include/xrack/host.h) · [Apple 二进制包分发](https://developer.apple.com/documentation/xcode/distributing-binary-frameworks-as-swift-packages)

## 构建和发布

在 macOS 上用 Bazel 构建两个 SDK，并编译一个导入 Android AAR 的消费 APK。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile:android_sdk //bindings/mobile/consumer:android_sdk_consumer
android_aar="$(realpath bazel-bin/bindings/mobile/xrack-mobile.aar)"
bazel build --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile:XRackMobileCore //crates/xrack-compiler:xrackc
framework="$(bazel cquery --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false --output=files \
  //bindings/mobile:XRackMobileCore | grep '\.zip$')"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bindings/mobile:package_sdk -- release \
  --version 0.12.0 --android-aar "$android_aar" --ios-framework "$(realpath "$framework")" \
  --android-sources "$PWD/crates/xrack-platform-winit/android" \
  --apple-compiler "$(realpath bazel-bin/crates/xrack-compiler/xrackc)" \
  --license "$PWD/LICENSE-APACHE" --license "$PWD/LICENSE-MIT" --out "$PWD/.tools/mobile-sdk-release"
```

移动发布与 Cargo 和 VS Code 共用 `v<version>` tag。手动启动 **Release XRack Mobile SDKs** 会生成 Actions 产物。推送匹配工作区版本的主干 tag 时，Bazel 构建产物上传到同一个 GitHub Release。之后 Maven Central 发布 AAR、POM 和 Gradle 脚本，SwiftPM 分发仓库发布引用二进制与编译器的同版本 tag。发布后用新缓存运行两个独立的消费者验证。 [发布工作流](../.github/workflows/release-mobile-sdk.yml)

首次发布需要配置两个 GitHub Actions 环境。

- `maven-central` 环境使用 Sonatype Central Portal 验证 `io.github.smallsunsun1`，配置 `XRACK_MAVEN_USERNAME`、`XRACK_MAVEN_TOKEN`、`XRACK_MAVEN_SIGNING_KEY` 和 `XRACK_MAVEN_SIGNING_PASSPHRASE`。签名密钥使用可导入的 ASCII-armored GPG 私钥，发布其公钥供 Central 验证。 [Central 发布 API](https://central.sonatype.org/publish/publish-portal-api/)
- `swift-package` 环境使用公开的 [SwiftPM 分发仓库](https://github.com/smallsunsun1/xrack-swift)。在主仓库设置仓库变量 `XRACK_SWIFT_PACKAGE_REPOSITORY` 为 `smallsunsun1/xrack-swift`。在分发仓库添加允许写入的 SSH deploy key，把私钥保存在 `swift-package` 环境的 `XRACK_SWIFT_PACKAGE_DEPLOY_KEY`。该密钥的权限限于分发仓库。分发仓库存放 Swift 源文件、插件与版本清单，二进制留在 XRack 主仓库的 GitHub Release。 [GitHub deploy key](https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys)

# XRack 移动 SDK

移动 SDK 带有已编译的 XRack 解释器和原生宿主。Gradle 和 Xcode 可下载与你声明的 SDK 同版本的 `xrackc`，并在构建应用时编译 `.xr`。以下 `X.Y.Z` 是首次发布到各依赖渠道后的 SDK 版本，使用对应的版本号替换。

## Android

SDK 支持 Android API 26 及以上。发布用的 AAR 包含 `arm64-v8a` 和 `x86_64`，Android 会为设备或模拟器选用对应的原生库。消费项目使用 `compileSdk = 36` 或更高版本，Kotlin 项目使用能读取 Kotlin 2.4 元数据的编译器。Gradle 项目的 `settings.gradle.kts` 保留 `mavenCentral()` 和 `google()`。解压 Android SDK 归档后，也可以把其中的 `maven/` 注册为本地 Maven 仓库。[Android ABI](https://developer.android.com/ndk/guides/abis) · [Android AAR 发布说明](https://developer.android.com/build/publish-library)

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

在 `gradle.properties` 设置 `xrackVersion=X.Y.Z`，将入口放在 App 模块的 `src/main/xr/main.xr`。Gradle 校验同版本的编译器归档，再把 `xrack/ui.mlir`、接口和资源目录放进 APK。可以用 `xrackEntry` 指定同一源码树里的另一个入口。`prepareBundledUi` 将它们复制到应用私有目录，供独立 Activity 或 `XRackSurfaceView.open` 使用。首次复制大型资源时可在后台执行，再回主线程打开组件。

```kotlin
val module = XRackSdk.prepareBundledUi(this)
startActivity(XRackSdk.createIntent(this, module, "App"))
```

[独立 Gradle 示例](../bindings/mobile/verification/android) 从发布仓库导入 AAR 和编译脚本。示例使用 `import { Canvas } from "xrack/ui/canvas.xr";` 从编译器包加载标准模块。Gradle 将模块和可执行文件一起安装，并在它们变化后重新编译 `.xr`。

### 嵌入 Android 页面

`XRackSurfaceView` 可加到原生 View 布局，也可以由 Compose 的 `AndroidView` 托管。它直接在 Android `Surface` 上呈现。应用在主线程调用 `open` 和属性接口，在 Activity 或 Compose 视图永久销毁时调用 `close()`。系统重建 Surface 时，同一个组件实例保留其属性和业务状态。

```kotlin
val view = XRackSurfaceView(context)
view.open(module, "Consumer")
view.setInt("count", 10L)
val count = view.getInt("count")
```

`//bindings/mobile/consumer:android_sdk_consumer` 的 `EmbeddedActivity` 展示了 XRack 布局和宿主按钮共同组成的页面。宿主可以读写公开属性，并接收 `.xr` 点击时调用的业务回调。

在 Android 模拟器上，可用 `//bindings/mobile/consumer:embedded_android_ui_test` 验证 SDK 包中的点击、调整视图尺寸和返回前台。这个宿主侧测试接收 `--test_arg=--apk=<APK 绝对路径>` 与 `--test_arg=--serial=<模拟器编号>`。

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

`XRackCompile` 把 `ui.mlir`、`ui.json` 和 `XRackResources.bundle` 加入该 target 的资源包。用 `Bundle.module` 取得两个文件的 URL，运行时会从同一资源包读取图片等文件。`XRackView` 是 UIKit 视图，`XRackContent` 可放进 SwiftUI 布局。两者在 `CAMetalLayer` 上直接呈现，跟随视图尺寸和像素密度。视图按所属 `UIWindowScene` 的激活状态暂停或恢复绘制与输入，离开窗口时释放呈现表面。

```swift
import XRackMobile

let component = try XRackComponent(module: moduleURL, interface: interfaceURL, exportedName: "Consumer")
let view = XRackView(component: component)
try component.setInt("count", to: 10)
```

原生宿主也可用 C ABI 绑定。含编译器的 iOS SDK ZIP 解压后可用 **Add Local Package** 添加。ZIP 内的 `XRackCompile` 使用自带的 `xrackc` 和 `xrack/ui` 标准模块，可以离线编译 `.xr`。[独立 Xcode 示例](../bindings/mobile/verification/make_ios_consumer.py) · [公开 C ABI](../bindings/cpp/include/xrack/host.h) · [Apple 二进制包分发](https://developer.apple.com/documentation/xcode/distributing-binary-frameworks-as-swift-packages)

### App 资源目录

将图片、字体、翻译和通过相对路径打开的本地媒体放在 UI 源码树下。打包会保留资源子目录，导入的 `.xr` 仍可用相对于声明文件的路径引用同一树内的资源。仅把要随 App 分发的文件放在 UI 树里。自动扫描会跳过 `.xr` 源码、隐藏文件和符号链接。编译期引用范围外的资源会报错。宿主在运行时提供的绝对路径或网络媒体地址继续由宿主管理。

自定义构建可调用 `xrackc UI/main.xr --emit runtime-bundle --bundle-root UI -o build/xrack-ui`。随 App 分发输出中的 `ui.mlir`、`ui.json` 和 `XRackResources.bundle`，并保持三个产物相邻。

独立 Xcode 示例的 `XRackConsumer` scheme 带有 XCUITest，验证语义激活、触摸回调、调整尺寸和重新挂载后宿主仍能读取同一组件的状态。

## 属性和业务回调

Swift 和 Kotlin SDK 都可以使用 `XRackValue` 传递 `bool`、`int`、`float`、`string`、具名记录及列表。列表保存元素类型，支持整数、字符串和具名记录，包括空列表。为 `.xr` 中声明的回调注册 `on` 后，界面可以把操作参数交给原生宿主。宿主也可以用 `invoke` 调用同一个回调并获取返回值。

```xr
export component SearchPanel inherits Window {
    in-out property <string> query: "XRack";
    in-out property <string> result: "";
    callback search(string) -> string;

    VerticalLayout {
        Button { text: "Search"; clicked => { root.result = root.search(root.query); } }
        Label { text <- root.result; }
    }
}
```

```kotlin
view.setValue("query", XRackValue.String("XRack"))
view.on("search") { arguments ->
    val query = (arguments.single() as XRackValue.String).value
    XRackValue.String("Selected $query")
}
val result = view.invoke("search", XRackValue.String("XRack"))
```

```swift
try component.set("query", to: .string("XRack"))
try component.on("search") { _, arguments in
    guard case .string(let query)? = arguments.first else { return .string("") }
    return .string("Selected \(query)")
}
let result = try component.invoke("search", [.string("XRack")])
```

属性和回调接口在 UI 主线程上使用。再次注册同名回调会替换原有处理器。Android 在 `close()` 时释放处理器，Swift 的处理器随组件释放，可通过回调参数访问组件。网络请求等异步工作适合声明无返回值的回调，在 Kotlin 协程或 Swift `Task` 中执行，再回到主线程更新属性。

### 增量更新记录列表

属性和回调中的列表值按快照传递。要编辑 `.xr` 的 `in-out property <[Order]> orders`，用 `recordModel("orders")` 访问实时模型，再插入、替换、删除或移动指定行。替换和移动保留原有行身份，保留下来的其他行也保持身份。下标从 0 开始，移动的目标是行的新位置。模型读取支持公开只读属性，写入会检查属性权限和记录字段类型。

Swift 模型对象关联创建它的 `XRackComponent`。在 Android 上，每次 `XRackSurfaceView.open()` 后获取当前组件的模型对象。

```kotlin
val orders = view.recordModel("orders")
val first = orders.row(0)
orders.replace(0, first.copy(fields = first.fields + ("title" to XRackValue.String("已处理"))))
```

```swift
let orders = try component.recordModel("orders")
if case .record(let type, var fields) = try orders.row(at: 0) {
    fields["title"] = .string("已处理")
    try orders.replace(at: 0, with: .record(type: type, fields: fields))
}
```

### 界面语言

Kotlin 与 Swift SDK 创建组件时会读取应用的系统语言偏好。系统语言改变时，仍挂载的 Android 视图可在配置变更事件中更新译文，UIKit 视图会在所属场景激活时重新读取语言偏好。应用也可以使用 Kotlin 的 `view.setLocale("fr-CA")` 或 Swift 的 `try component.setLocale("fr-CA")` 指定语言，传入 `null` 或 `nil` 恢复跟随系统。在 iOS 上将语言包列入 `CFBundleLocalizations`，Android 应用可通过 `android:localeConfig` 向系统设置声明支持的语言。[移动语言示例](../examples/mobile-localization/README.md) · [Android 应用语言](https://developer.android.com/guide/topics/resources/app-languages) · [iOS 语言选择](https://developer.apple.com/library/archive/qa/qa1828/_index.html)

### 网络状态

Android 用 `XRackNetworkMonitor(context)` 观察默认网络，其 `status` 是 `StateFlow<XRackNetworkStatus>`。在 UI 生命周期内收集状态，结束时取消收集协程并调用 `close()`。消费应用需声明 `android.permission.ACCESS_NETWORK_STATE`。

Swift 用 `XRackNetworkMonitor()` 启动观察，在 `Task` 中通过 `for await status in monitor.updates` 接收更新。保留监视对象直到订阅结束，调用 `cancel()` 会停止观察并结束流。两端可以把状态写入同一组 `.xr` 属性。[网络状态示例](../examples/mobile-network/README.md)

### 设备认证

在用户点击解锁或确认敏感操作后，Kotlin 协程可调用 `XRackDeviceAuthentication.authenticate(activity, "解锁私密笔记")`，Swift 主线程的 `Task` 可调用 `try await XRackDeviceAuthentication.authenticate(reason: "解锁私密笔记")`。两端都返回通过、取消或不可用。只有通过才能执行需要二次验证的操作。取消宿主任务会关闭对应的系统请求。

Android 应用声明 `android.permission.USE_BIOMETRIC`。支持的系统使用强生物识别或系统锁屏凭据，API 26 至 29 使用系统锁屏凭据。启用 Face ID 的 iOS 应用在 Info.plist 中写入 `NSFaceIDUsageDescription`。认证只返回操作结果，应用可在自己的生命周期内决定何时重新锁定页面。要保护存储中的资料，继续使用相应的加密和凭据存储机制。[设备认证示例](../examples/mobile-authentication/README.md) · [Android BiometricPrompt](https://developer.android.com/reference/android/hardware/biometrics/BiometricPrompt.Builder) · [Apple LocalAuthentication](https://developer.apple.com/documentation/localauthentication/lacontext)

### 移动端系统栏

Android 的宿主可在主线程调用 `XRackSystemBars(...).applyTo(window)`。在 UIKit 中，用 `XRackViewController(component:systemBars:)` 作为窗口根控制器，再修改控制器的 `systemBars`。如需把它放在现有容器控制器内，由父控制器通过 UIKit 的子控制器转发接口决定系统栏外观。[系统栏示例](../examples/mobile-system-bars/README.md)

### 接收外部文档

宿主继续通过自己的 Activity 或场景代理接收系统事件。Kotlin 将 `onCreate` 或 `onNewIntent` 收到的 Intent 传入 `XRackOpenedDocuments.copyFromIntent(context, intent, maxTotalBytes)`，在协程中读取 `files`，再通过 `use` 或 `close()` 释放批次。

Swift 将场景代理收到的文件 URL 传入 `try await XRackOpenedDocuments.copy(from: urls, maxTotalBytes: limit)`。冷启动用 `UIScene.ConnectionOptions.urlContexts`，运行中用 `scene(_:openURLContexts:)`。SDK 在工作线程进行协调读取，返回的批次持有缓存文件直到对象释放。两端均按批次处理上限，失败时清理临时副本。[接收文档示例](../examples/mobile-documents/README.md)

### 选择和另存文件

在用户点击后，Kotlin 可调用 `XRackDocumentPicker.pickFiles(activity, mimeTypes = listOf("text/plain"), limit = 1)`，Swift 对应 `try await XRackDocumentPicker.pickFiles(from: controller, contentTypes: [.plainText], limit: 1)`。系统文件界面允许选择本地或文档提供方中的文件。一次可选 1 到 32 份，默认共用 64 MiB 的复制上限。SDK 按系统返回的顺序复制文件，取消时返回 `null` 或 `nil`。读取期间请保留批次对象。[Android 文档选择](https://developer.android.com/guide/components/intents-common#OpenFile) · [UIKit 文件选择器](https://developer.apple.com/documentation/uikit/uidocumentpickerviewcontroller)

要另存一份文件，调用 Kotlin 的 `XRackDocumentPicker.exportFile(activity, file)` 或 Swift 的 `try await XRackDocumentPicker.exportFile(url, from: controller)`。SDK 先创建私有快照，再由用户在系统文件界面选择保存位置。保存完成返回 `true`，用户取消返回 `false`。Android 用系统另存为界面处理文件名，iOS 通过系统文件选择器导出副本。

Android 的 `EmbeddedActivity` 可用 `--ez xrack-document-picker true` 启动。回归用例运行 `embedded_android_ui_test` 并传入 `--test_arg=--document-picker`。iOS 用 `make_ios_consumer.py --document-picker` 生成工程并运行 `DocumentPickerUITests`。测试通过系统文件界面打开文档、取消、保存副本，再读回导出的文件。[共用 `.xr` 示例](../bindings/mobile/consumer/document_picker.xr)

### 从系统相册选图

在用户回调中用 Kotlin 的 `XRackPhotoPicker.pickImages(activity, limit = 2)`，或 Swift 的 `try await XRackPhotoPicker.pickImages(from: controller, limit: 2)`。两端都调用系统相册，只接收用户选择的图片。Android 在系统 Photo Picker 不可用时使用图片文件选择器。iOS 在支持的资产上优先保留当前格式。[Android Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker) · [Apple 选图示例](https://developer.apple.com/documentation/PhotoKit/selecting-photos-and-videos-in-ios)

一次可选 1 到 32 张，`maxTotalBytes` 的默认值为 64 MiB。SDK 按系统返回的顺序复制到应用私有目录，支持有序选择的系统会保留用户点选顺序。用户取消时返回 `null` 或 `nil`。复制失败时整批回滚。请在读取期间保留选择对象，Android 用 `close()` 释放副本，Swift 在选择对象释放时清理。

两端的 SDK 验证项目加载同一份 `.xr`。Android 可用 `EmbeddedActivity` 的 `--ez xrack-photo-picker true` 启动，或在专用模拟器上运行 `//bindings/mobile/consumer:embedded_android_ui_test`，在常规的 APK 和模拟器参数之外传入 `--test_arg=--photo-picker`。iOS 用 `make_ios_consumer.py` 的 `--photo-picker` 选项生成工程。运行 `PhotoPickerUITests` 前，用 `xcrun simctl addmedia` 依次向测试模拟器导入 48×48 和 64×48 像素的图片，确保它们是最近添加的两张。[共用选图示例](../bindings/mobile/consumer/photo_picker.xr)

### 系统分享

在用户点击后，Kotlin 可调用 `XRackShareSheet.shareText(activity, text)` 或 `shareFiles(activity, files)`。Swift 对应 `try await XRackShareSheet.shareText(text, from: controller)` 和 `shareFiles(urls, from: controller)`。iPad 会使用当前窗口中的 `anchor` 视图定位弹层，省略时以宿主视图中央为锚点。[Android Sharesheet](https://developer.android.com/training/sharing/send) · [UIKit 分享弹层](https://developer.apple.com/documentation/uikit/uiactivityviewcontroller)

Android 在系统报告用户选择了目标或执行了分享面板动作时返回 `true`，iOS 在所选操作完成时返回 `true`。关闭分享面板返回 `false`。文件分享一次接收 1 到 32 份文件，`maxTotalBytes` 默认为 64 MiB。系统收到的是私有副本，Android 目标应用通过临时只读 URI 取得副本，副本可供接收方在面板关闭后读取。Android 临时缓存有效期为一天，iOS 在系统操作结束后释放副本。

Android 的验证项目可用 `--ez xrack-share-sheet true` 启动，或使用 `embedded_android_ui_test` 的 `--test_arg=--share-sheet` 和 `--test_arg=--share-receiver-apk=<接收端 APK>`。iOS 用 `make_ios_consumer.py` 的 `--share-sheet` 选项生成项目，在 iPad 模拟器运行 `ShareSheetUITests`。[共用分享示例](../bindings/mobile/consumer/share_sheet.xr)

## 页面状态恢复

宿主用 `saveState` 选择要保存的公开可写属性。快照支持布尔值、整数、浮点数、字符串、整数或字符串列表，以及具名记录和记录列表。恢复会创建一个新组件，在初始化完成后写入属性，然后由宿主挂载视图。格式版本、组件名和属性类型都会在挂载前检查。遇到过时或损坏的快照时，可按应用的迁移规则处理，或用默认值创建页面。

Android 可以用 `Bundle` 在 Activity 重建时传递小型页面状态。把选择、草稿或数据库记录 ID 放入快照，让应用的数据层继续负责持久化大型数据。[Android 页面状态](https://developer.android.com/topic/libraries/architecture/views/saving-states-views)

```kotlin
val stateKey = "com.example.app.editor"
view.open(module, "Editor", restoring = savedInstanceState?.getByteArray(stateKey))

// 在 Activity.onSaveInstanceState 中保存。
outState.putByteArray(stateKey, view.saveState("draft", "route-path"))
```

iOS 在 `Info.plist` 配置 `UIWindowSceneDelegate`，并在 `NSUserActivityTypes` 声明恢复活动的类型。场景失活时可以更新 `scene.userActivity`，在 `stateRestorationActivity(for:)` 把它交给 UIKit。重新连接场景时从 `sceneSession.stateRestorationActivity` 取回快照。[UIKit 场景恢复](https://developer.apple.com/documentation/uikit/uiscenedelegate/staterestorationactivity%28for%3A%29)

```swift
let stateKey = "com.example.app.editor"
let saved = sceneSession.stateRestorationActivity?.userInfo?[stateKey] as? Data
let component = try XRackComponent(module: moduleURL, interface: interfaceURL,
                                   exportedName: "Editor", restoring: saved)

// 在 sceneWillResignActive 中更新场景的状态恢复活动。
let activity = NSUserActivity(activityType: stateKey)
activity.addUserInfoEntries(from: [stateKey: try component.saveState(["draft", "route-path"])])
activity.requiredUserInfoKeys = [stateKey]
scene.userActivity = activity
```

要恢复完整页面栈，可以保存业务定义的路由列表，在新组件上调用一个执行 `navigation.reset-to(route-path)` 的公开回调，再挂载视图。移动 SDK 示例的 `RestorationConsumer` 演示草稿、记录列表和两级页面栈。Android 示例支持 `--ez xrack-restore true`，宿主侧测试可加 `--test_arg=--restoration`，验证后台进程回收后重新打开原任务的恢复结果。iOS 的 `XRackConsumer` scheme 使用 `--restore-state`，由 `UIWindowSceneDelegate` 保存并恢复场景活动。验证时先让应用进入后台，再从 Xcode 结束进程并重新启动。

## 多窗口与分屏

每个 Android Activity 或 iPadOS `UIWindowScene` 可以持有自己的 XRack 组件。把文档或工作区的标识交给宿主，并按窗口分别保存状态。XRack 继续按各自窗口的尺寸布局和绘制。Android 的输入连接随窗口焦点失效，激活分屏窗口的首个触摸手势会在焦点回调后交付。iOS 的键盘和编辑菜单随所属场景的键窗口切换。 Android 默认在编辑器聚焦时打开软键盘；宿主也可设置 `showSoftInputOnFocus = false`，自行控制键盘显示，同时保留输入连接。

- **Android** 示例用 `--es xrack-window A` 打开工作区 A。点 **Open window B** 以文档任务打开另一个 Activity，系统可在支持分屏时相邻显示两者。运行 `accessibility_probe` 的 `embedded-windows` 用例时，给 A 加上传入参数 `--ez xrack-window-probe true`，让测试通过真实输入连接提交文本，由宿主控制软键盘的显示。[Android 多窗口](https://developer.android.com/develop/ui/views/layout/support-multi-window-mode)
- **iPadOS** 示例用 `--windows` 启动。点 **Show window B** 创建第二个原生场景，随后用按钮在已打开的两个场景间切换。示例通过 `UISceneSession.userInfo` 查找已有场景，并随场景活动保存各自的草稿和计数。[UIKit 多窗口](https://developer.apple.com/documentation/uikit/supporting-multiple-windows-on-ipad)

## 嵌入视图的无障碍

`XRackSurfaceView` 和 `XRackView` 从布局和绘制共用的场景生成无障碍树，交给 Android 的原生节点提供器和 iOS 的无障碍容器。可以在 `.xr` 中用 `accessible-name` 为按钮、滑块等控件标注名称。嵌入视图支持焦点、按钮激活、文本值编辑、范围值调整和滚动视口。无障碍动作会走同一份组件状态和回调，原生宿主可以照常读取变更后的属性。

Android 的 `//examples/android:accessibility_probe` 在 `embedded-sdk` 场景下通过系统无障碍接口直接激活虚拟按钮、设置滑块进度。iOS 的 `XRackConsumer` UI 测试通过 UIKit 无障碍元素激活 XRack 按钮，并验证控件在调整尺寸和重新挂载后仍可操作。

## 嵌入视图的输入法

在 `XRackSurfaceView` 或 `XRackView` 中聚焦 `LineEdit`、`TextEdit` 等可编辑控件时，宿主会连接系统键盘。键盘类型跟随控件的 `input-type`，输入法可以读取选区、提交组合文本或在当前光标两侧编辑。中文等输入法的组合内容绘制在控件内，确认后才更新 `.xr` 的文本绑定并触发 `edited`。

Android 的 `embedded-sdk` 探针和 iOS 的 `XRackConsumer` UI 测试可验证跨 emoji 选区、中文组合输入、提交后的光标，以及 `.xr` 回调次数。

### 硬件键盘

外接键盘跟随原生窗口和嵌入视图的焦点。将焦点放入 XRack 后，可以用 Tab 和 Shift+Tab 切换控件，用方向键移动文本光标，用空格激活聚焦的按钮。`.xr` 快捷键中的 `Primary` 在 Android 上对应 Ctrl，在 iOS 和 iPadOS 上对应 Command。编辑控件继续通过系统输入法处理组合文本。

SDK 消费示例的 `HardwareKeyboardConsumer` 可以验证文本编辑、焦点切换和快捷键。Android 启动 `EmbeddedActivity` 时传入 `--ez xrack-keyboard true`，iOS 的 `XRackConsumer` scheme 使用 `--keyboard`。

聚焦输入框，输入 `12`，按左方向键再输入 `3`，界面应显示 `Draft: [132]`。按 Ctrl+A 或 Command+A 后输入 `4`，应显示 `Draft: [4]`。按 Tab 和空格应使 `Confirmed` 加一，按 `Primary+Shift+K` 应使 `Shortcut` 加一，最后按 Shift+Tab 返回输入框。Android 的 `embedded-keyboard` 探针可以自动验证这条路径，iOS 模拟器可从连接的键盘或通过模拟器 HID 事件执行。

### 长按编辑菜单

在嵌入视图的 `LineEdit` 等文本控件上长按，可以用编辑菜单执行选中、复制、剪切和粘贴。剪切会在系统剪贴板写入成功后更新 `.xr` 文本，粘贴使用当前选区。密码字段的菜单遵守 XRack 的复制和剪切限制。

长按选词后，可以拖动选区任一端的手柄，另一端保持原位。拖到多行编辑框边缘时，文本会继续滚动以延伸选区。松开手柄后，编辑菜单会按更新后的选区重新打开。Android 使用系统编辑菜单。iOS 在选区可拖动时显示 UIKit 浮动工具栏，在光标处保留系统编辑菜单。

SDK 消费示例的 `TextMenuConsumer` 展示了从一个输入框剪切、到另一个输入框粘贴的流程。Android 启动示例时传 `--ez xrack-edit-menu true`，iOS 的 `XRackConsumer` scheme 使用 `--edit-menu`。

### 安全区和键盘避让

嵌入视图把系统栏、屏幕缺口和软键盘与自身相交的区域转成逻辑像素。`.xr` 的 `Window` 内容会在本地安全区内布局。如果 SwiftUI、UIKit 或 Android 宿主已经预留空间，XRack 只处理仍覆盖嵌入视图的部分。

停靠键盘会缩小可用内容区。包住输入控件的 `ScrollView` 可以把焦点带回可见区域。iOS 浮动键盘遮挡输入框时，适用的滚动容器可以临时移动内容，保留应用绑定的滚动位置。

SDK 消费示例的 `GeometryConsumer` 用顶部和底部锚点展示变化。Android 启动 `EmbeddedActivity` 时可传 `--ez xrack-geometry true`，加上 `--ez xrack-geometry-padded true` 验证由宿主预留安全区的布局。iOS 的 `XRackConsumer` scheme 使用 `--geometry` 和可选的 `--geometry-safe-host`。

## 嵌入页面的系统返回

Android 的 `XRackSurfaceView.handleBack()` 和 Swift 的 `XRackView.handleBack()` 处理一次返回。XRack 先处理当前编辑菜单和弹层，再尝试返回 `StackView` 的上一页。`close-on-escape: false` 的弹层和拒绝离页的 `leave-requested` 都会消费本次返回。根页返回 `false`，由原生宿主继续导航。

使用 AndroidX `ComponentActivity` 的宿主可以把 `canHandleBack` 和 `onBackAvailabilityChanged` 接到返回分发器。只在 XRack 可以消费返回时启用回调，根页继续使用系统或原生导航组件的返回路径。[AndroidX 返回导航](https://developer.android.com/guide/navigation/navigation-custom-back)

```kotlin
import androidx.activity.OnBackPressedCallback

val xrackBack = object : OnBackPressedCallback(view.canHandleBack) {
    override fun handleOnBackPressed() {
        if (view.handleBack()) return
        // 场景可能在系统派发事件前已经切到根页。
        isEnabled = false
        onBackPressedDispatcher.onBackPressed()
    }
}
onBackPressedDispatcher.addCallback(this, xrackBack)
view.onBackAvailabilityChanged = { xrackBack.isEnabled = it }
```

iOS 可在 UIKit 导航栏的返回按钮中调用同一个入口。嵌入视图的无障碍容器也将 UIKit 的 `accessibilityPerformEscape()` 转交给 XRack。交互式导航手势由外层 `UINavigationController` 管理。[UIKit 无障碍 Escape](https://developer.apple.com/documentation/objectivec/nsobject-swift.class/accessibilityperformescape%28%29)

```swift
if !xrackView.handleBack() {
    navigationController?.popViewController(animated: true)
}
```

Android 消费示例支持 `--ez xrack-back true`，iOS 的 `XRackConsumer` 使用 `--back`。两者用同一个 `BackConsumer` 验证先关闭弹层、再询问离页守卫，最后把根页返回交给宿主。

## 系统外观和辅助功能偏好

嵌入视图会在宿主配置变化后重绘。`.xr` 窗口声明 `color-scheme: system;` 时，默认配色跟随宿主的深浅色。未声明 `layout-direction` 的界面使用 Android 应用语言或 UIKit 宿主视图的方向，局部容器仍可显式指定方向。Android 宿主应在应用 Manifest 中声明 `android:supportsRtl="true"`，让原生视图也随语言切换方向。

iOS 的 Dynamic Type 和 Android 的系统字体大小同时影响文字测量和绘制。Android 以 16sp 正文为基准，将系统缩放换算成 XRack 的统一比例。iOS 支持增强对比度、粗体文本、开关标签、按钮形状和无颜色区分设置。Android 12 起支持系统粗体文本，Android 14 起读取系统对比度。系统关闭动画或启用减少动态效果时，声明式属性动画和 `StackView` 过渡直接到达最终状态。

Android 的 `--ez xrack-appearance true` 和 iOS 的 `--appearance` 会打开同一个 `AppearanceConsumer`。 独立 Rust 应用也可以运行这个组件，使用原生设置验证同样的布局和动画行为。可通过系统设置改变主题、字体大小和动画偏好。对照两行文字可以检查继承方向与显式从左到右的区别，点 **Change width** 可以观察动画。iOS 示例的 **Change host traits** 可以在应用内切换视图的主题、字体大小和方向。[独立应用示例与 Android 回归命令](../examples/mobile-appearance/README.md)

在 Android 13 及以上的测试模拟器上，可用 `bazel run //bazel:adb -- -s <模拟器编号> shell cmd locale set-app-locales dev.xrack.sdk.consumer --locales ar` 切到阿拉伯语，再省略 `--locales ar` 恢复跟随系统语言。[Android 应用语言设置](https://developer.android.com/guide/topics/resources/app-languages)

## 嵌入视图的文件拖放

在 `XRackSurfaceView` 和 `XRackView` 中声明 `DropArea { accept-files: true; }` 就可以接收系统拖入的文件。Android 从拖放事件取得临时 `content://` 读取授权，iOS 在 `UIDropInteraction` 中向文件提供方请求副本。应用可通过 `file-extensions` 筛选目标，用 `position-changed` 和 `exited` 提供拖动反馈。[Android 多窗口拖放](https://developer.android.com/develop/ui/views/touch-and-input/drag-drop/multi-window) · [UIKit 拖放](https://developer.apple.com/documentation/uikit/making-a-view-into-a-drop-destination)

每批最多 32 个文件，共用 64 MiB 的复制上限。XRack 在复制完成后复查目标及扩展名，按源顺序把应用私有副本的路径交给 `files-entered` 和 `files-dropped`。复制失败时可处理 `files-failed`。嵌入视图关闭时清理副本，需要长期保留的文件应在业务回调中移入应用自己的存储目录。

两套 SDK 示例加载同一个 `FileDropConsumer`。Android 用 `--ez xrack-file-drop true` 启动 `EmbeddedActivity`，从 **Drag two documents** 拖到 **Drop text files**。也可运行 `//bindings/mobile/consumer:embedded_android_ui_test` 并传入 `--test_arg=--file-drop`。iOS 用 `make_ios_consumer.py --file-drop` 生成 SDK 测试项目，运行 `FileDropUITests`。用例检查文件顺序及内容，并拒绝混合扩展名和复制期间失效的目标。[共用 .xr 示例](../bindings/mobile/consumer/file_drop.xr)

## 嵌入视图的多点触控

Android 的 `XRackSurfaceView` 和 iOS 的 `XRackView` 会把各触点交给 XRack，沿用 `.xr` 的 `ScaleRotateGestureHandler` 和 `TouchArea.multi-touch`。双指缩放和旋转可绑定到界面内容。手势接管触点后，后续事件由手势处理器消费，直到抬手。系统取消触摸、嵌入表面卸载或窗口失去焦点时，XRack 会取消正在处理的手势并释放触点。

SDK 消费示例的 `GestureConsumer` 提供手势画板、触点计数和点击探针。Android 安装 `android_sdk_consumer` APK 后，用 `bazel run //bazel:adb -- shell am start -n dev.xrack.sdk.consumer/.EmbeddedActivity --ez xrack-gestures true` 打开。iOS 的 `XRackConsumer` scheme 使用 `--gestures` 启动参数打开同一份 `.xr` 界面。

## 系统触觉反馈

应用可在 UI 回调中明确选择反馈。Kotlin 使用 `view.performHapticFeedback(XRackHapticFeedback.Selection)`，Swift 使用 `view.performHapticFeedback(.selection)`。还支持轻、中、重三种冲击，以及成功、警告和错误反馈。嵌入视图须附加到当前获得焦点的窗口。Android 使用 `View.performHapticFeedback`，由系统应用用户的触感设置。iOS 的返回值表示请求是否交给了 UIKit，实际反馈由系统和硬件决定。[Android 触觉反馈 API](https://developer.android.com/develop/ui/views/haptics/haptics-apis) · [UIKit 反馈生成器](https://developer.apple.com/documentation/uikit/uifeedbackgenerator)

Android 消费示例用 `--ez xrack-haptics true`，iOS 用 `--haptics`，两者加载同一个 `HapticConsumer`。界面显示请求次数与宿主接收状态。独立 Rust 应用可用 `DesktopWindow::perform_haptic_feedback` 请求同样的反馈。[触觉反馈示例](../examples/mobile-feedback/README.md)

## 构建和发布

在 macOS 上用 Bazel 构建两个 SDK，并编译一个导入 Android AAR 的消费 APK。

```sh
bazel build --config=android --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile:android_sdk_universal //bindings/mobile/consumer:android_sdk_consumer
android_aar="$(realpath bazel-bin/bindings/mobile/xrack-mobile-universal.aar)"
bazel build --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false \
  //bindings/mobile:XRackMobileCore //crates/xrack-compiler:xrackc
framework="$(bazel cquery --config=mobile-sdk --repo_env=CARGO_BAZEL_ISOLATED=false --output=files \
  //bindings/mobile:XRackMobileCore | grep '\.zip$')"
bazel run --repo_env=CARGO_BAZEL_ISOLATED=false //bindings/mobile:package_sdk -- release \
  --version 0.13.0 --android-aar "$android_aar" --ios-framework "$(realpath "$framework")" \
  --android-sources "$PWD/crates/xrack-platform-winit/android" \
  --apple-compiler "$(realpath bazel-bin/crates/xrack-compiler/xrackc)" \
  --license "$PWD/LICENSE-APACHE" --license "$PWD/LICENSE-MIT" --out "$PWD/.tools/mobile-sdk-release"
```

平时调试可用 `--config=android` 构建 arm64 APK，用 `--config=android-x86_64` 构建 Intel 模拟器 APK。`//bindings/mobile:android_sdk` 生成对应的单 ABI AAR，适合本地增量开发。

需要在嵌入视图中播放视频时，构建 AAR 和 XCFramework 加上 `--config=mobile-media`。后续的 Kotlin 和 Swift 接入方式相同，`.xr` 资源包可携带本地视频。 [移动 MediaPlayer 示例](../examples/video/MOBILE.md)

移动发布与 Cargo 和 VS Code 共用 `v<version>` tag。手动启动 **Release XRack Mobile SDKs** 会生成 Actions 产物。推送匹配工作区版本的主干 tag 时，Bazel 构建产物上传到同一个 GitHub Release。之后 Maven Central 发布 AAR、POM 和 Gradle 脚本，SwiftPM 分发仓库发布引用二进制与编译器的同版本 tag。发布后用新缓存运行两个独立的消费者验证。 [发布工作流](../.github/workflows/release-mobile-sdk.yml)

首次发布需要配置两个 GitHub Actions 环境。

- `maven-central` 环境使用 Sonatype Central Portal 验证 `io.github.smallsunsun1`，配置 `XRACK_MAVEN_USERNAME`、`XRACK_MAVEN_TOKEN`、`XRACK_MAVEN_SIGNING_KEY` 和 `XRACK_MAVEN_SIGNING_PASSPHRASE`。签名密钥使用可导入的 ASCII-armored GPG 私钥，发布其公钥供 Central 验证。 [Central 发布 API](https://central.sonatype.org/publish/publish-portal-api/)
- `swift-package` 环境使用公开的 [SwiftPM 分发仓库](https://github.com/smallsunsun1/xrack-swift)。在主仓库设置仓库变量 `XRACK_SWIFT_PACKAGE_REPOSITORY` 为 `smallsunsun1/xrack-swift`。在分发仓库添加允许写入的 SSH deploy key，把私钥保存在 `swift-package` 环境的 `XRACK_SWIFT_PACKAGE_DEPLOY_KEY`。该密钥的权限限于分发仓库。分发仓库存放 Swift 源文件、插件与版本清单，二进制留在 XRack 主仓库的 GitHub Release。 [GitHub deploy key](https://docs.github.com/en/authentication/connecting-to-github-with-ssh/managing-deploy-keys)

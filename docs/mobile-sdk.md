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

[独立 Kotlin／Gradle 示例](../bindings/mobile/verification/android) 从发布仓库导入 AAR 和编译脚本，并在 Activity 中嵌入 `XRackSurfaceView`。把 [共用 UI 示例](../bindings/mobile/verification/sdk_ui) 的内容复制到项目的 `src/main/xr/`。示例使用 `import { Canvas } from "xrack/ui/canvas.xr";` 从编译器包加载标准模块。Gradle 将模块和可执行文件一起安装，并在它们变化后重新编译 `.xr`。

### 嵌入 Android 页面

`XRackSurfaceView` 可加到原生 View 布局，也可以由 Compose 的 `AndroidView` 托管。它直接在 Android `Surface` 上呈现。应用在主线程调用 `open` 和属性接口，在 Activity 或 Compose 视图永久销毁时调用 `close()`。系统重建 Surface 时，同一个组件实例保留其属性和业务状态。

```kotlin
val view = XRackSurfaceView(context)
view.open(module, "Consumer")
view.setInt("count", 10L)
val count = view.getInt("count")
```

`//bindings/mobile/consumer:android_sdk_consumer` 的 `EmbeddedActivity` 展示了 XRack 布局和宿主按钮共同组成的页面。宿主可以读写公开属性，并接收 `.xr` 点击时调用的业务回调。

在 Android 模拟器上，可用 `//bindings/mobile/consumer:embedded_android_ui_test` 验证 SDK 包中的点击、调整视图尺寸和返回前台。这个宿主侧测试接收 `--test_arg=--apk=<APK 绝对路径>` 与 `--test_arg=--serial=<模拟器编号>`。独立 Gradle 示例启用边到边布局后，在原生根布局应用系统栏和屏幕缺口的 insets，使宿主按钮保持可点击。[Android 边到边布局](https://developer.android.com/develop/ui/views/layout/edge-to-edge)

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

## 在 Compose 和 SwiftUI 中嵌入 XRack

在启用 Compose 的 Android 项目中设置 Gradle 属性 `xrackCompose=true`，并声明应用使用的 `androidx.compose.ui:ui` 依赖。XRack 的 Gradle 脚本从同版本 SDK 的源码包读取 `dev.xrack.platform.compose.XRackContent`，随应用编译。[AndroidView 生命周期](https://developer.android.com/reference/kotlin/androidx/compose/ui/viewinterop/AndroidView.composable)

```kotlin
XRackContent(
    identity = module to "CompositionHost",
    onMount = { view ->
        view.open(module, "CompositionHost")
        null
    },
    onUpdate = { view ->
        val label = XRackValue.String(title)
        if (view.getValue("host-label") != label) view.setValue("host-label", label)
    },
)
```

Compose 重组时保留同一 `identity` 对应的视图和组件状态，`onUpdate` 可把宿主状态同步给 XRack。更换 `identity` 或离开组合时，适配器调用 `onMount` 返回的清理函数并关闭原生视图。内部容器是 `FrameLayout`，可用于挂载锚定网页。

SwiftUI 的 `XRackContent` 可在 `onMount` 接收 UIKit 视图。替换 `XRackComponent` 或离开视图树时，调用本次挂载返回的清理函数。[SwiftUI 的 UIKit 视图生命周期](https://developer.apple.com/documentation/swiftui/uiviewrepresentable)

```swift
XRackContent(component, onMount: { view in
    guard let web = try? view.attachWebView(anchor: "preview", url: pageURL) else {
        return nil
    }
    return { web.close() }
})
```

[两端共用的生命周期示例](../bindings/mobile/consumer/composition_host.xr)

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

### 生成 Kotlin 和 Swift 类型接口

启用类型接口后，编译器从同一份 .xr 生成 `XRackUI`。每个导出组件都有对应类型，属性提供 `get` 方法，可写属性另有 `set` 方法，回调提供 `on` 和 `invoke` 方法。公开记录、枚举和列表保留具体类型。当前生成器支持移动 SDK 可传输的布尔值、整数、浮点数、字符串、颜色、长度、记录、枚举和列表。无法映射的公开类型会在生成时报告。

Android 在 Gradle 属性里设置 `xrackKotlinPackage=dev.example.ui`，脚本会将 `XRackUI.kt` 注册到该构建变体，同时把 UI 模块和资源打进 APK。在应用中将 `XRackSurfaceView` 和准备好的 MLIR 模块传给生成的组件。[Android 变体生成源码接口](https://developer.android.com/reference/tools/gradle-api/8.13/com/android/build/api/variant/SourceDirectories)

```kotlin
val ui = XRackUI.HostProbe(view, XRackSdk.prepareBundledUi(this))
ui.setRows(listOf(XRackUI.SearchRow("Shanghai", XRackUI.Place("CN", listOf("office")), 1.0)))
val count: Long = ui.getCount()
ui.onSearch { query -> updateSearch(query) }
```

Swift 在使用 `XRackCompile` 的目标目录下创建空文件 `UI/.xrack-swift-bindings`，生成的 `XRackUI.swift` 会随目标编译。将生成组件的 `component` 交给 `XRackContent` 或 `XRackView` 即可嵌入。

```swift
let ui = try XRackUI.HostProbe(module: moduleURL, interface: interfaceURL)
try ui.setState(.ready(value0: .init(name: "Shanghai", tags: ["office"])))
let state = try ui.getState()
try ui.onSearch { query in updateSearch(query) }
```

其他构建系统可直接执行 `xrackc --emit kotlin --kotlin-package dev.example.ui main.xr -o XRackUI.kt` 或 `xrackc --emit swift main.xr -o XRackUI.swift`。使用 `--emit runtime-bundle --mobile-bindings kotlin` 或 `swift` 可一次生成类型接口、MLIR 和资源包。[例子使用的公开接口](../bindings/host_probe.xr)

### 颜色和长度

导出 `color` 和 `length` 属性时，生成的宿主接口分别使用 `XRackColor` 和 `XRackLength`。长度使用逻辑像素，保留小数。颜色是 `0xRRGGBBAA` 的 sRGB 值，最后一个字节是透明度。Kotlin 可通过 `XRackColor.fromArgb(argb)` 和 `toArgb()` 对接 Android 的颜色格式，Swift 可直接使用 `XRackColor(red:green:blue:alpha:)`。

颜色和长度也可作为回调参数、返回值或记录字段。使用原生 `XRackValue` 接口时，分别传递 `Color`／`Length` 或 Swift 的 `.color`／`.length`。对公开可写属性调用 `saveState` 时可以保存这些值，恢复时保留颜色通道和长度精度。[主题值往返示例](../bindings/mobile/consumer/visual_values.xr)

### 增量更新记录列表

属性和回调中的列表值按快照传递。要编辑 `.xr` 的 `in-out property <[Order]> orders`，用 `recordModel("orders")` 访问实时模型，再插入、替换、删除或移动指定行。替换和移动保留原有行身份，保留下来的其他行也保持身份。下标从 0 开始，移动的目标是行的新位置。模型读取支持公开只读属性，写入会检查属性权限和记录字段类型。

生成的 Kotlin 和 Swift 接口为公开记录列表提供 `modelOrders()` 这样的类型化访问方法。返回的模型直接接受生成的 `Order` 类型，读写行时使用和属性、回调相同的类型转换。只读列表的模型提供计数、读行和按键查找。

```kotlin
val orders = ui.modelOrders()
val key = orders.key(selectedIndex)
// 网络请求完成后，在 UI 线程查找并更新当初选中的行。
val row = orders.row(key)
if (row != null) orders.replace(key, row.copy(title = newTitle))
```

```swift
let orders = try ui.modelOrders()
let key = try orders.key(at: selectedIndex)
if let row = try orders.row(for: key) {
    try orders.replace(key, with: .init(title: newTitle, accent: row.accent))
}
```

行键跟随同一个模型里的行，插入、移动或替换行值时保持稳定。删除该行或给属性绑定一个新列表后，按旧键查找会返回空，按旧键替换或删除会返回 `false`。行键随运行时模型存活，应用若要跨重启关联记录，可使用业务数据中的持久 ID。[类型化列表和行状态示例](../bindings/mobile/consumer/record_models.xr)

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

### 前后台切换

Kotlin 和 Swift 宿主可以用 `XRackApplicationLifecycle` 观察所在页面的系统生命周期。活跃状态适合刷新页面，暂时失去交互时可以暂停轮询，进入后台时可以保存草稿。订阅提供最新状态，连续的短暂切换可能合并。进入后台后的可用执行时间由系统决定。[独立 Rust 应用的生命周期入口](desktop.md#移动端应用事件)

在 Android 主线程创建 `XRackApplicationLifecycle(activity)`。其 `state` 是 `StateFlow<XRackApplicationState>`，可以读取 `state.value` 或在 UI 协程中收集。分屏、对话框等场景下，当前 Activity 仍可见但失去窗口焦点时会进入 `Inactive`。Activity 停止时进入 `Background`，销毁时自动解除系统监听。提前结束观察时调用 `close()`，并取消收集协程。[Android Activity 生命周期](https://developer.android.com/reference/android/app/Application.ActivityLifecycleCallbacks)

在 Swift 主线程用当前窗口的 `UIWindowScene` 创建 `XRackApplicationLifecycle(scene:)`，同步读取 `state`，或在任务中用 `for await state in lifecycle.updates` 更新业务状态。每个场景各自报告 `.active`、`.inactive` 和 `.background`。保留观察对象直到任务结束，调用 `cancel()` 或场景断开时，更新流会结束。[UIKit 场景生命周期](https://developer.apple.com/documentation/uikit/managing-your-app-s-life-cycle)

两端共用同一个 .xr 示例。Android 通过 `embedded_android_ui_test --test_arg=--application-lifecycle` 验证对话框、回到桌面和重新激活。iOS 用 `make_ios_consumer.py --application-lifecycle` 生成工程并运行 `ApplicationLifecycleUITests`。[共用生命周期示例](../bindings/mobile/consumer/application_lifecycle.xr)

### 凭据存储

`XRackCredentialStore` 适合保存刷新令牌等小段二进制数据。读写都在工作线程完成。写入同名条目会覆盖原值，删除缺失条目也会成功。读取返回 `null` 或 `nil` 时表示条目缺失，空字节值仍是已保存的数据。宿主可以把登录状态写给 .xr 组件，令牌本身留在业务代码中。

Kotlin 构造函数接受应用或 Activity 的 `Context`。SDK 与独立 Rust 应用复用 Android Keystore 后端，密钥由系统保管，加密记录保存在应用私有的 `no_backup` 目录。[Android Keystore](https://developer.android.com/privacy-and-security/keystore)

```kotlin
val credentials = XRackCredentialStore(activity)
credentials.write("refresh-token", tokenBytes)
val restoredToken = credentials.read("refresh-token")
// 用户退出登录时调用 credentials.remove("refresh-token")。
```

Swift 通过宿主应用的 Keychain 访问凭据。条目仅在设备解锁时可读，并绑定到当前设备。应用使用自己的签名与默认 Keychain 访问范围。验证工程为模拟器单独配置应用身份。[Apple Keychain 可访问级别](https://developer.apple.com/documentation/security/ksecattraccessiblewhenunlockedthisdeviceonly)

```swift
let credentials = XRackCredentialStore()
try await credentials.write("refresh-token", value: tokenData)
let restoredToken = try await credentials.read("refresh-token")
// 用户退出登录时调用 try await credentials.remove("refresh-token")。
```

Android 用 `--ez xrack-credentials true` 启动嵌入示例，也可运行 `embedded_android_ui_test` 并传入 `--test_arg=--credentials`。iOS 用 `make_ios_consumer.py --credentials` 生成签名配置和测试工程，然后运行 `CredentialStoreUITests`。两端使用同一份凭据示例界面。[共用 .xr 示例](../examples/mobile-credentials/credentials.xr)

### 设备认证

在用户点击解锁或确认敏感操作后，Kotlin 协程可调用 `XRackDeviceAuthentication.authenticate(activity, "解锁私密笔记")`，Swift 主线程的 `Task` 可调用 `try await XRackDeviceAuthentication.authenticate(reason: "解锁私密笔记")`。两端都返回通过、取消或不可用。只有通过才能执行需要二次验证的操作。取消宿主任务会关闭对应的系统请求。

Android 应用声明 `android.permission.USE_BIOMETRIC`。支持的系统使用强生物识别或系统锁屏凭据，API 26 至 29 使用系统锁屏凭据。启用 Face ID 的 iOS 应用在 Info.plist 中写入 `NSFaceIDUsageDescription`。认证只返回操作结果，应用可在自己的生命周期内决定何时重新锁定页面。要保护存储中的资料，继续使用相应的加密和凭据存储机制。[设备认证示例](../examples/mobile-authentication/README.md) · [Android BiometricPrompt](https://developer.android.com/reference/android/hardware/biometrics/BiometricPrompt.Builder) · [Apple LocalAuthentication](https://developer.apple.com/documentation/localauthentication/lacontext)

### 前台定位

嵌入式宿主可用 `XRackLocationClient` 读取一次当前位置，或为地图页订阅连续更新。定位结果包含经纬度、水平精度（米）和测量时间。连续更新按最新结果缓冲。取消调用任务或订阅时释放系统监听，宿主退到后台时也会结束定位。

Kotlin 构造函数接受 Activity 及其 AndroidX `Lifecycle`。应用在自己的 Manifest 声明 `ACCESS_COARSE_LOCATION`，需要精确定位时再声明 `ACCESS_FINE_LOCATION`，并由宿主发起权限申请。用户选择大致定位后，`authorization()` 返回 `APPROXIMATE`，仍可使用同一组接口。[Android 定位权限](https://developer.android.com/develop/sensors-and-location/location/permissions/runtime)

```kotlin
val location = XRackLocationClient(this, lifecycle)
// 在宿主确认授权后，从协程调用。
val fix = location.current()
location.updates(minimumDistanceMeters = 10f).collect { position ->
    updateMap(position.latitude, position.longitude)
}
```

Swift 在 Info.plist 提供 `NSLocationWhenInUseUsageDescription`，并用当前窗口的 `UIWindowScene` 构造客户端。SwiftUI 或 UIKit 页面都可在用户点击后用 `requestAuthorization()` 请求使用期间权限。系统选择「大致位置」时返回 `.approximate`。[Apple Core Location](https://developer.apple.com/documentation/corelocation/cllocationmanager)

Kotlin 的 `observeAuthorization()` 返回授权状态的 Flow，宿主回到前台时重新查询。Swift 的同名接口返回场景观察对象，也接收 Core Location 的授权变化回调。两者都区分大致和精确位置；观察授权本身不会启动定位。离开页面时可取消 Kotlin 收集任务，或在 Swift 调用观察对象的 `cancel()`。[Core Location 授权变化](https://developer.apple.com/documentation/corelocation/cllocationmanagerdelegate/locationmanagerdidchangeauthorization%28_%3A%29)

```swift
let location = XRackLocationClient(scene: windowScene)
let access = try await location.requestAuthorization()
if access == .precise || access == .approximate {
    let fix = try await location.current()
    for try await position in try location.updates(minimumDistanceMeters: 10) {
        updateMap(position.latitude, position.longitude)
    }
}
```

Android 可用 `--ez xrack-location true` 启动 SDK 示例，也可把 SDK 消费 APK 传给 `//examples/mobile-location:android_location_ui_test`，加上 `--test_arg=--embedded`。iOS 用 `make_ios_consumer.py --location` 生成 Xcode 工程。两端复用独立应用的界面和设备回归用例。[定位示例](../examples/mobile-location/README.md)

### 本地通知

嵌入式应用可把本地提醒交给系统调度。同一个 ID 会替换仍在等待的提醒。取消时同时移除待发送的提醒和系统通知中心里已经显示的提醒。用户点击通知后，宿主取得 ID 和可选的业务路由，并决定打开哪个页面。

Android 13 及以后，应用在自己的 Manifest 声明 `POST_NOTIFICATIONS` 并从界面请求权限。用 `XRackLocalNotifications.isEnabled(activity)` 检查应用和提醒渠道的开关。在协程中安排提醒，延迟单位为毫秒，系统会按非精确闹钟策略投递。[Android 通知权限](https://developer.android.com/develop/ui/views/notifications/notification-permission) · [Android 闹钟调度](https://developer.android.com/reference/android/app/AlarmManager)

Kotlin 的 `XRackLocalNotifications.observeSettings(activity)` 分别返回应用通知总开关和提醒渠道状态。渠道可能尚未创建、已启用或被关闭。应用已开启通知且提醒渠道存在时，`openSettings(activity)` 会直接打开渠道设置，否则打开应用的通知设置。Swift 的 `observeSettings(in:)` 返回授权、提醒、声音和角标设置，可用 `openSettings()` 打开本应用的通知设置。两端都在对应页面重新激活后刷新状态。[Android 渠道设置](https://developer.android.com/reference/android/provider/Settings#ACTION_CHANNEL_NOTIFICATION_SETTINGS) · [Apple 通知设置](https://developer.apple.com/documentation/usernotifications/unnotificationsettings)

```kotlin
XRackLocalNotifications.schedule(activity, XRackLocalNotifications.Request(
    id = "field-trip", title = "出行提醒", body = "查看今天的行程",
    route = "itinerary/42", delayMillis = 60_000,
))
// 需要撤回时调用 XRackLocalNotifications.cancel(activity, "field-trip")
```

通知会打开安排提醒的 Activity。在 `onCreate` 和 `onNewIntent` 中调用 `XRackLocalNotifications.activation(intent)`，取出 `id` 和 `route`。路由照应用的普通导航规则处理。需要设备重启后恢复提醒时，按示例在宿主 Manifest 声明 `RECEIVE_BOOT_COMPLETED`，并给 SDK 的私有接收器增加 `BOOT_COMPLETED` 过滤器。[示例 Manifest](../examples/mobile-notifications/AndroidManifest.xml)

iOS 用 `authorizationStatus()` 查询权限，用 `requestAuthorization()` 请求权限。延迟单位为秒。宿主在应用启动时设置自己的 `UNUserNotificationCenterDelegate`，在 `didReceive` 中调用 `XRackLocalNotifications.activation(from: response)`，并由 `willPresent` 决定前台如何显示。使用 UIKit 场景时也可从 `UIScene.ConnectionOptions.notificationResponse` 处理冷启动。[Apple 本地通知](https://developer.apple.com/documentation/usernotifications/scheduling-a-notification-locally-from-your-app) · [通知代理](https://developer.apple.com/documentation/usernotifications/unusernotificationcenterdelegate)

```swift
if try await XRackLocalNotifications.requestAuthorization() {
    try await XRackLocalNotifications.schedule(.init(
        id: "field-trip", title: "出行提醒", body: "查看今天的行程",
        route: "itinerary/42", delay: 60
    ))
}
// 需要撤回时调用 XRackLocalNotifications.cancel(id: "field-trip")
```

Android 用 `--ez xrack-reminders true` 启动验证项目，或运行 `embedded_android_ui_test` 并传入 `--test_arg=--local-notifications`。iOS 用 `make_ios_consumer.py --local-notifications` 生成项目并运行 `LocalNotificationsUITests`。[共用 .xr 示例](../bindings/mobile/consumer/local_notifications.xr)

### 外部链接和深链

`XRackAppLinks` 可以从用户操作打开浏览器、系统注册的其他应用或宿主自己的系统设置。Android 的 `openExternalUrl(activity, url)` 和 Swift 的 `try await openExternalURL(url)` 返回系统是否接受请求。相对地址和 `file:`、`content:`、`intent:` 等协议会被拒绝。Android 和 Swift 宿主分别用 `openAppSettings(activity)` 和 `await openAppSettings()` 打开设置。[Android 系统链接](https://developer.android.com/training/package-visibility/use-cases#open-urls) · [Swift 系统链接](https://developer.apple.com/documentation/uikit/uiapplication/open(_:options:completionhandler:))

Android 在宿主 Activity 的 Manifest 注册 `VIEW`、`DEFAULT`、`BROWSABLE` 和应用支持的协议或域名。把 `onCreate` 与 `onNewIntent` 收到的 Intent 传给 `XRackAppLinks.incomingUrl(intent)`。单窗口应用可配置 `singleTop`，让栈顶的 Activity 接收新的链接。[Android 深链配置](https://developer.android.com/guide/navigation/design/deep-link)

UIKit 宿主可用 `XRackAppLinks.incomingURLs(from: options)` 读取连接场景时的入口，用同名方法处理 `openURLContexts`，并在 `scene(_:continue:)` 中用 `incomingURL(from: activity)` 读取 Universal Link。SwiftUI 可在 `onOpenURL` 里把系统传入的 URL 交给 `incomingURL(url)`。自定义协议在 `CFBundleURLTypes` 注册，HTTPS 入口需要配置系统的域名关联。路由仍由应用按允许的协议、域名和路径校验后处理。[UIKit 场景连接](https://developer.apple.com/documentation/uikit/uiscene/connectionoptions) · [iOS Universal Links 配置](https://developer.apple.com/documentation/xcode/supporting-universal-links-in-your-app)

SDK 示例用深链打开订单并显示解码后的查询参数。Android 把 SDK APK 传给 `embedded_android_ui_test` 并附加 `--test_arg=--app-links`。iOS 用 `make_ios_consumer.py --app-links` 生成工程并运行 `AppLinksUITests`。[共用 .xr 示例](../bindings/mobile/consumer/app_links.xr)

### 嵌入网页

`XRackSurfaceView.attachWebView(anchor, url, enableMessages = true)` 和 `XRackView.attachWebView(anchor:url:enableMessages:)` 可把原生网页放到 .xr 中的具名矩形上。Android 把 SurfaceView 作为 `FrameLayout` 的直接子视图，SDK 将网页添加到同一个容器。iOS 直接挂到 UIKit 视图。锚点使用完整可见的无变换矩形。弹层出现时网页暂时隐藏，窗口进入后台时释放原生页面，回到前台按最后一次指定的 URL 加载。

句柄可用来导航、收发文本和关闭页面。网页向 Android 发送消息时调用 `window.xrackPostMessage(text)`，向 iOS 发送时调用 `window.webkit.messageHandlers.xrack.postMessage(text)`。Android 主文档在 `xrack-ready` 事件后可发送。宿主通过 `takeMessage()` 读取，`postMessage()` 在网页触发 `xrack` 事件。启用消息后，传输限制在首次 URL 的同源主文档。单条文本上限为 64 KiB，接收队列最多保留 32 条。[独立应用的 WebView API](desktop.md#应用内-webview) · [共用 UI 示例](../bindings/mobile/consumer/web_view.xr)

APK 测试用 `embedded_android_ui_test --test_arg=--web-view` 启动本地网页服务。iOS 使用 `make_ios_consumer.py --web-view` 生成工程，再用 `python3 -m http.server 37831 --bind 127.0.0.1 --directory bindings/mobile/verification/web_view` 启动测试网页，运行 `WebViewUITests`。

### 移动端系统栏

Android 的宿主可在主线程调用 `XRackSystemBars(...).applyTo(window)`。在 UIKit 中，用 `XRackViewController(component:systemBars:)` 作为窗口根控制器，再修改控制器的 `systemBars`。如需把它放在现有容器控制器内，由父控制器通过 UIKit 的子控制器转发接口决定系统栏外观。[系统栏示例](../examples/mobile-system-bars/README.md)

### 接收外部文档

宿主继续通过自己的 Activity 或场景代理接收系统事件。Kotlin 将 `onCreate` 或 `onNewIntent` 收到的 Intent 传入 `XRackOpenedDocuments.copyFromIntent(context, intent, maxTotalBytes)`，在协程中读取 `files`，再通过 `use` 或 `close()` 释放批次。

Swift 将场景代理收到的文件 URL 传入 `try await XRackOpenedDocuments.copy(from: urls, maxTotalBytes: limit)`。冷启动用 `UIScene.ConnectionOptions.urlContexts`，运行中用 `scene(_:openURLContexts:)`。SDK 在工作线程进行协调读取，返回的批次持有缓存文件直到对象释放。两端均按批次处理上限，失败时清理临时副本。[接收文档示例](../examples/mobile-documents/README.md)

### 选择和另存文件

在用户点击后，Kotlin 可调用 `XRackDocumentPicker.pickFiles(activity, mimeTypes = listOf("text/plain"), limit = 1)`，Swift 对应 `try await XRackDocumentPicker.pickFiles(from: controller, contentTypes: [.plainText], limit: 1)`。系统文件界面允许选择本地或文档提供方中的文件。一次可选 1 到 32 份，默认共用 64 MiB 的复制上限。SDK 按系统返回的顺序复制文件，取消时返回 `null` 或 `nil`。读取期间请保留批次对象。[Android 文档选择](https://developer.android.com/guide/components/intents-common#OpenFile) · [UIKit 文件选择器](https://developer.apple.com/documentation/uikit/uidocumentpickerviewcontroller)

要另存一份文件，调用 Kotlin 的 `XRackDocumentPicker.exportFile(activity, file)` 或 Swift 的 `try await XRackDocumentPicker.exportFile(url, from: controller)`。SDK 先创建私有快照，再由用户在系统文件界面选择保存位置。保存完成返回 `true`，用户取消返回 `false`。Android 用系统另存为界面处理文件名，iOS 通过系统文件选择器导出副本。

Android 的 `EmbeddedActivity` 可用 `--ez xrack-document-picker true` 启动。回归用例运行 `embedded_android_ui_test` 并传入 `--test_arg=--document-picker`。iOS 用 `make_ios_consumer.py --document-picker` 生成工程并运行 `DocumentPickerUITests`。测试通过系统文件界面打开文档、取消、保存副本，再读回导出的文件。[共用 `.xr` 示例](../bindings/mobile/consumer/document_picker.xr)

### 记住用户选择的目录

Kotlin 用 `XRackDocumentPicker.pickDirectory(activity)` 打开系统目录选择器并保留读取授权，把返回目录的 `bookmark` 存到应用私有数据。下次启动时用 `XRackDocumentDirectory.restore(context, bookmark)` 恢复。用户忘记目录时用 `releaseReadAccess()` 释放系统授权，原有句柄也会失效。如果目录已移走，可以直接用 `XRackDocumentDirectory.releaseReadAccess(context, bookmark)` 释放旧授权。[Android 持久目录授权](https://developer.android.com/training/data-storage/shared/documents-files#persist-permissions)

Swift 对应 `try await XRackDocumentPicker.pickDirectory(from: controller)`，通过 `try await directory.bookmarkData()` 取得可保存的 `Data`，下次用 `try await XRackDocumentDirectory.restore(bookmark)` 恢复。SDK 在读取期间打开 security scope，结束后关闭。应用忘记目录时丢弃目录对象和书签。书签失效或权限被撤销时，可让用户重新选择。[Apple Files 目录访问](https://developer.apple.com/documentation/uikit/providing-access-to-directories)

两端都可以用 `entries()` 列出当前目录，或对目录项继续调用 `entries()`。文件项的 `read(maxBytes:)` 返回受大小限制的字节。Android 用 `embedded_android_ui_test --test_arg=--directory-access` 验证。iOS 用 `make_ios_consumer.py --directory-access` 生成工程，并在测试模拟器安装独立的 Files 来源后运行 `DirectoryAccessUITests`。[共用 .xr 示例](../bindings/mobile/consumer/directory.xr) · [iOS 测试文件来源](../bindings/mobile/verification/ios/seed_directory_fixture.py)

需要把报告或草稿保存到该目录时，选择和恢复目录都传入 `writable: true`，并与书签一起保存访问模式。两端都可以在授权目录或其子目录中创建文件和子目录。同名冲突会报错，已有内容保留。Android 用 `releaseAccess()` 同时撤销读写授权。[Android 文档提供方写入](https://developer.android.com/reference/android/provider/DocumentsContract.Document#FLAG_DIR_SUPPORTS_CREATE) · [Apple Files 目录访问](https://developer.apple.com/documentation/uikit/providing-access-to-directories)

```kotlin
val folder = XRackDocumentDirectory.restore(context, bookmark, writable = true)
val reports = folder.createDirectory("reports")
reports.createFile("draft.txt", "text/plain", "Draft report".encodeToByteArray())
```

```swift
let folder = try await XRackDocumentDirectory.restore(bookmark, writable: true)
let reports = try await folder.createDirectory(named: "reports")
try await reports.createFile(named: "draft.txt", contents: Data("Draft report".utf8))
```

### 拍照和媒体权限

嵌入式应用可以用 Kotlin 的 `XRackCamera.capturePhoto(activity)` 或 Swift 的 `try await XRackCamera.capturePhoto(from: controller)` 打开系统相机。用户取消时返回 `null` 或 `nil`，拍摄成功时返回持有应用私有 JPEG 的对象。读取或分享文件期间要保留该对象，Kotlin 在结束后调用 `close()`，Swift 在释放对象时清理文件。要持久保存照片，可在释放前复制到业务目录。两端均可用 `maxBytes` 限制接受的文件大小。[Android 相机 Intent](https://developer.android.com/guide/components/intents-common#CapturePhoto) · [UIKit 相机来源](https://developer.apple.com/documentation/uikit/uiimagepickercontroller/issourcetypeavailable(_:))

Android 使用系统相机 Activity，XRack 只为当前拍摄授予临时输出 URI。应用声明了 `CAMERA` 时，由宿主先取得授权。Kotlin 用 `XRackMediaPermissions.status(context, permission)` 查询相机或麦克风状态，宿主用 `permission.manifestPermission` 发起运行时授权，并在结果回调中重新查询。[Android 运行时权限](https://developer.android.com/training/permissions/requesting)

iOS 宿主在 Info.plist 中提供 `NSCameraUsageDescription` 或 `NSMicrophoneUsageDescription`。相机可用时，拍摄接口会向系统请求相机授权。宿主也可单独调用 `try XRackMediaPermissions.status(.microphone)` 或 `try await XRackMediaPermissions.request(.microphone)`。无可用相机时，拍摄会返回可区分的 `XRackCamera.Error.unavailable`。[AVFoundation 媒体授权](https://developer.apple.com/documentation/avfoundation/avcapturedevice/authorizationstatus(for:))

用 Kotlin 的 `XRackMediaPermissions.observe(activity, permission)` 或 Swift 的 `XRackMediaPermissions.observe(_:in:)` 观察授权状态。它们会在所属 Activity 或场景激活时查询系统，适合在用户从应用设置返回后更新按钮和提示。观察过程只读状态。Android 可取消收集协程，Swift 应保留观察对象并在离开页面时调用 `cancel()`。系统撤销权限时可能结束应用进程，下次启动会读取当时的授权状态。[Android 权限生命周期](https://developer.android.com/training/permissions/requesting) · [UIKit 场景激活](https://developer.apple.com/documentation/uikit/uiscene/didactivatenotification)

Android 用 `embedded_android_ui_test` 的 `--test_arg=--camera` 跑拍摄、取消和文件释放用例。iOS 用 `make_ios_consumer.py --camera` 生成 Xcode 消费工程并运行 `CameraUITests`。[共用 .xr 示例](../bindings/mobile/consumer/camera.xr)

### 麦克风音频帧

`XRackVoiceCapture` 与独立 Rust 应用复用移动端的音频采集实现。每帧提供 480 个 `Float` 样本，对应 48 kHz 单声道 PCM 的 10 毫秒音频。用帧序号检查丢帧。队列有固定容量，业务处理跟不上时会丢弃音频帧，避免延迟不断增长。[Rust 语音输入接口](desktop.md#移动端语音输入)

Android 宿主先在 Manifest 声明并请求 `RECORD_AUDIO`，授权后在有窗口焦点的 Activity 上调用 `XRackVoiceCapture.start(activity)`。在协程中等待 `nextFrame()`。从主线程调用 `close()` 停止；待处理的读取结束后返回 `null`。[Android 麦克风权限](https://developer.android.com/training/permissions/requesting)

iOS 宿主在 Info.plist 声明 `NSMicrophoneUsageDescription`。用 `XRackMediaPermissions.request(.microphone)` 开启授权，再从活跃场景调用 `try XRackVoiceCapture.start(in: scene)`。在任务里用 `try await capture.nextFrame()` 读取音频，调用 `stop()` 或放开采集对象即可请求停止。[Apple 麦克风用途说明](https://developer.apple.com/documentation/bundleresources/information-property-list/nsmicrophoneusagedescription)

Activity 或窗口场景进入后台时自动停止，返回前台后由业务重新发起。应用可以将帧交给编码器、语音识别或通话传输层。Android 的 `embedded_android_ui_test --test_arg=--voice-capture` 和 iOS 的 `make_ios_consumer.py --voice-capture` 复用同一个录音界面。两端的自动化回归使用虚拟音频设备，覆盖帧传递和停止流程。[麦克风示例](../examples/mobile-voice/voice.xr)

### 播放语音帧

Android 调用 `XRackVoicePlayback.start(activity)`，Swift 调用 `try XRackVoicePlayback.start(in: scene)`。设备在工作线程打开，网络或音频任务可以调用 `enqueue(frame)` 送入 48 kHz 单声道 PCM。设备启动期间会返回 `Opening`，准备好后返回 `Accepted`。内部队列最多保留 12 帧，积压时优先保留最新数据。用 `playedSamples()` 读取音频回调已经消耗的单声道样本数。

宿主可同时持有采集和播放句柄。Android 关闭播放调用 `close()`，Swift 调用 `stop()`。两端进入后台时都会停止接收新帧并清理队列。只播放远端音频时无需麦克风授权。编解码、收发包和抖动缓冲由业务层提供，系统输出路线由平台音频会话决定。

同一个麦克风示例提供 **Start local loopback**，把采集帧交给播放设备。真实设备上建议戴耳机操作，自动化回归使用虚拟音频设备并验收已消耗的样本数。[语音回环示例](../examples/mobile-voice/README.md)

### 从系统相册选图

在用户回调中用 Kotlin 的 `XRackPhotoPicker.pickImages(activity, limit = 2)`，或 Swift 的 `try await XRackPhotoPicker.pickImages(from: controller, limit: 2)`。两端都调用系统相册，只接收用户选择的图片。Android 在系统 Photo Picker 不可用时使用图片文件选择器。iOS 在支持的资产上优先保留当前格式。[Android Photo Picker](https://developer.android.com/training/data-storage/shared/photo-picker) · [Apple 选图示例](https://developer.apple.com/documentation/PhotoKit/selecting-photos-and-videos-in-ios)

一次可选 1 到 32 张，`maxTotalBytes` 的默认值为 64 MiB。SDK 按系统返回的顺序复制到应用私有目录，支持有序选择的系统会保留用户点选顺序。用户取消时返回 `null` 或 `nil`。复制失败时整批回滚。请在读取期间保留选择对象，Android 用 `close()` 释放副本，Swift 在选择对象释放时清理。

两端的 SDK 验证项目加载同一份 `.xr`。Android 可用 `EmbeddedActivity` 的 `--ez xrack-photo-picker true` 启动，或在专用模拟器上运行 `//bindings/mobile/consumer:embedded_android_ui_test`，在常规的 APK 和模拟器参数之外传入 `--test_arg=--photo-picker`。iOS 用 `make_ios_consumer.py` 的 `--photo-picker` 选项生成工程。运行 `PhotoPickerUITests` 前，用 `xcrun simctl addmedia` 依次向测试模拟器导入 48×48 和 64×48 像素的图片，确保它们是最近添加的两张。[共用选图示例](../bindings/mobile/consumer/photo_picker.xr)

### 保存图片到系统相册

在用户点击后，Kotlin 可用 `XRackPhotoLibrary.saveImage(context, file)` 保存本地图片，也可传入 `displayName` 指定名称。方法返回相册副本的 `content://` URI。Android 10 及以上通过 MediaStore 写入 `Pictures`，写完才发布，应用可以直接读取自己写入的副本。Android 8 至 9 需要宿主声明并请求 `WRITE_EXTERNAL_STORAGE`，建议将该权限的 `maxSdkVersion` 设为 28。[Android 共享媒体存储](https://developer.android.com/training/data-storage/shared/media)

Swift 对应 `try await XRackPhotoLibrary.saveImage(fileURL)`，返回 Photos 资源的本地标识符。应用的 Info.plist 只需添加 `NSPhotoLibraryAddUsageDescription`。首次保存会触发系统授权，用户拒绝时返回错误。若要让用户选择已有图片，可继续使用系统照片选择器。[Apple 添加照片权限](https://developer.apple.com/documentation/avfoundation/requesting-authorization-to-capture-and-save-media)

保存完成前请保留源文件。两端 SDK 都可以保存拍摄的 JPEG、从其他流程取得的图片，或应用生成的 PNG。验证示例把生成的图片保存到系统相册，删除源文件后再读回副本。Android 回归用 `embedded_android_ui_test --test_arg=--photo-library`，iOS 用 `make_ios_consumer.py --photo-library` 生成消费工程。[共用 .xr 示例](../bindings/mobile/consumer/photo_library.xr)

### 系统分享

在用户点击后，Kotlin 可调用 `XRackShareSheet.shareText(activity, text)` 或 `shareFiles(activity, files)`。Swift 对应 `try await XRackShareSheet.shareText(text, from: controller)` 和 `shareFiles(urls, from: controller)`。iPad 会使用当前窗口中的 `anchor` 视图定位弹层，省略时以宿主视图中央为锚点。[Android Sharesheet](https://developer.android.com/training/sharing/send) · [UIKit 分享弹层](https://developer.apple.com/documentation/uikit/uiactivityviewcontroller)

Android 在系统报告用户选择了目标或执行了分享面板动作时返回 `true`，iOS 在所选操作完成时返回 `true`。关闭分享面板返回 `false`。文件分享一次接收 1 到 32 份文件，`maxTotalBytes` 默认为 64 MiB。系统收到的是私有副本，Android 目标应用通过临时只读 URI 取得副本，副本可供接收方在面板关闭后读取。Android 临时缓存有效期为一天，iOS 在系统操作结束后释放副本。

Android 的验证项目可用 `--ez xrack-share-sheet true` 启动，或使用 `embedded_android_ui_test` 的 `--test_arg=--share-sheet` 和 `--test_arg=--share-receiver-apk=<接收端 APK>`。iOS 用 `make_ios_consumer.py` 的 `--share-sheet` 选项生成项目，在 iPad 模拟器运行 `ShareSheetUITests`。[共用分享示例](../bindings/mobile/consumer/share_sheet.xr)

### `.xr` 系统对话框

`XRackSurfaceView` 和 `XRackView` 可以直接呈现 `.xr` 中的 `MessageDialog` 和 `FileDialog`。在按钮回调里调用 `dialog.open()`，同一视图内的请求按调用顺序显示。系统结果回到发起请求的组件，进入 `finished`、`accepted`、`exported`、`canceled` 或 `failed` 等回调。[对话框语法](controls.md#原生对话框)

两端支持打开单个文件、打开多个文件、导入单个目录和批量导入目录。`accepted(paths)` 提供应用可直接读取的本地路径。目录副本保留子目录，并随嵌入组件释放。Android 批量导入时逐个选择目录，点 **Import selected folders** 确认。

导出文件时，设置 `mode: save-file`，把 `export-source` 绑定到已经写好的本地文件。宿主在显示面板前取一份快照，系统保存完成后触发 `exported()`。原生页面上发起的导出也可用 Kotlin 或 Swift 的 `XRackDocumentPicker.exportFile`。[Android 文件与目录选择器](https://developer.android.com/training/data-storage/shared/documents-files)

在 Android 消费示例里用 `--ez xrack-native-dialogs true` 启动，在 iOS 示例里用 `--native-dialogs`。**Queue confirmations** 会依次显示两个系统确认框，**Choose document** 和 **Choose directories** 会把选择结果交回界面，**Export report** 会保存报告副本。[共用 `.xr` 示例](../bindings/mobile/consumer/consumer.xr)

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

## 屏幕方向

Android 宿主为每个 Activity 保留一个 `XRackScreenOrientationController(this)`。进入需要横屏的页面时调用 `set(XRackScreenOrientation.LANDSCAPE)`，离开时用 `SYSTEM` 恢复首次请求前的 Activity 策略。方向影响整个 Activity，同一个窗口中的 XRack、Compose 和其他原生视图会一起重新布局。若宿主让系统在旋转时重建 Activity，页面和方向请求应由宿主按应用状态恢复。[Android 配置变化](https://developer.android.com/guide/topics/resources/runtime-changes)

iOS 宿主以 `XRackViewController` 作为窗口根控制器时，可在挂载后调用 `controller.setScreenOrientation(.landscape)`。用 `.portrait` 请求竖屏，用 `.system` 恢复控制器的默认旋转策略。可以传入 `onError` 接收 UIKit 的拒绝。允许的方向由应用的 `Info.plist` 或宿主委托和当前场景共同决定。使用裸 `XRackView` 或 `XRackContent` 时，由窗口的原生宿主控制器决定方向。[UIKit 方向策略](https://developer.apple.com/documentation/uikit/uiviewcontroller/supportedinterfaceorientations)

Android 16 的大屏和 iPad 分屏均可能继续按系统策略提供窗口尺寸。业务页面应始终按 XRack 收到的实际视口自适应。[Android 自适应窗口](https://developer.android.com/about/versions/16/behavior-changes-16#adaptive-layouts) · [UIKit 请求场景尺寸](https://developer.apple.com/documentation/uikit/uiwindowscene/requestgeometryupdate(_:errorhandler:))

## 嵌入视图的绘制时机

Android 的 `XRackSurfaceView` 使用 `Choreographer`，iOS 的 `XRackView` 使用 `CADisplayLink`。连续动效请求下一次屏幕刷新。普通定时事件等待自己的截止时间，再进入绘制队列。多个更新按照最早的请求合并为一次绘制。只有动画时钟在推进且画面可沿用时，宿主复用已提交的画面。显式请求绘制、视图变更以及动画造成的画面变化会提交新帧。可通过 `XRackView.submittedFrameCount` 或 `XRackSurfaceView.submittedFrameCount` 读取当前组件提交的帧数。应用进入后台或隐藏 XRack 视图时会取消待绘制的帧。`FrameAnimation` 在恢复绘制后的首帧间隔为零，后台停留时间也不会算进动画时钟。松手后的惯性滚动、回弹、翻页和选择轮吸附也随显示帧采样。[Android 帧回调](https://developer.android.com/reference/android/view/Choreographer) · [UIKit 显示链接](https://developer.apple.com/documentation/quartzcore/cadisplaylink)

## 渲染缓存回收

Android 的 `XRackSurfaceView` 在挂载期间接收系统内存裁剪回调。iOS 的 `XRackView` 在应用收到内存警告或进入后台时回收渲染缓存。嵌入视图卸载绘制表面时也会释放这些缓存，两端都会在下一帧从现有组件状态重建所需资源。宿主代码通过[页面状态恢复](#页面状态恢复)处理进程被系统重建的情况。

## 多窗口与分屏

每个 Android Activity 或 iPadOS `UIWindowScene` 可以持有自己的 XRack 组件。把文档或工作区的标识交给宿主，并按窗口分别保存状态。XRack 继续按各自窗口的尺寸布局和绘制。Android 的输入连接随窗口焦点失效，激活分屏窗口的首个触摸手势会在焦点回调后交付。iOS 的键盘和编辑菜单随所属场景的键窗口切换。 Android 默认在编辑器聚焦时打开软键盘；宿主也可设置 `showSoftInputOnFocus = false`，自行控制键盘显示，同时保留输入连接。

- **Android** 示例用 `--es xrack-window A` 打开工作区 A。点 **Open window B** 以文档任务打开另一个 Activity，系统可在支持分屏时相邻显示两者。运行 `accessibility_probe` 的 `embedded-windows` 用例时，给 A 加上传入参数 `--ez xrack-window-probe true`，让测试通过真实输入连接提交文本，由宿主控制软键盘的显示。[Android 多窗口](https://developer.android.com/develop/ui/views/layout/support-multi-window-mode)
- **iPadOS** 示例用 `--windows` 启动。点 **Show window B** 创建第二个原生场景，随后用按钮在已打开的两个场景间切换。示例通过 `UISceneSession.userInfo` 查找已有场景，并随场景活动保存各自的草稿和计数。[UIKit 多窗口](https://developer.apple.com/documentation/uikit/supporting-multiple-windows-on-ipad)

## 嵌入视图的无障碍

`XRackSurfaceView` 和 `XRackView` 从布局和绘制共用的场景生成无障碍树，交给 Android 的原生节点提供器和 iOS 的无障碍容器。可以在 `.xr` 中用 `accessible-name` 为按钮、滑块等控件标注名称。嵌入视图支持焦点、按钮激活、文本值编辑、范围值调整和滚动视口。无障碍动作会走同一份组件状态和回调，原生宿主可以照常读取变更后的属性。

可在状态文字上设置 `accessible-live: polite;` 或 `accessible-live: assertive;`。Android 把优先级映射到系统虚拟节点的 live region，并用该节点发出文本变更事件。iOS 由 AccessKit 将实时文本变化交给 UIKit。同步完成等普通状态适合 `polite`，紧急状态适合 `assertive`。更新文字无需移动焦点，空状态也不会生成新的播报内容。[同一份 .xr 的状态提示示例](../bindings/mobile/consumer/live_status.xr)

Android 的 `//examples/android:accessibility_probe` 在 `embedded-sdk` 场景下通过系统无障碍接口直接激活虚拟按钮、设置滑块进度。 实时区域回归用 `embedded_android_ui_test --test_arg=--live-status`，并把同一个探针 APK 作为 `--test_arg=--probe-apk=<APK 绝对路径>` 传给用例。iOS 的 `XRackConsumer` UI 测试通过 UIKit 无障碍元素激活 XRack 按钮，并验证控件在调整尺寸和重新挂载后仍可操作。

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

### 图片剪贴板

Kotlin 可以在前台 `Activity` 的按钮回调中调用 `XRackImageClipboard.copy(activity, file)` 和 `XRackImageClipboard.paste(activity)`。复制会把图片暂存到应用缓存，再由 Android 剪贴板分发只读内容 URI。粘贴返回 `XRackOpenedDocuments`，在画布加载前保留它，使用结束后调用 `close()`。[Android 剪贴板内容 URI](https://developer.android.com/develop/ui/views/touch-and-input/copy-paste)

Swift 可以用 `try await XRackImageClipboard.copy(file)` 复制本地图片。粘贴时，把 UIKit `UIPasteControl` 或 SwiftUI `PasteButton` 交给应用的 `NSItemProvider` 传给 `try await XRackImageClipboard.paste(from: providers)`。两端默认限制单次图片操作为 64 MiB，可以通过 `maxBytes` 调整。粘贴后可把私有文件路径传给 Canvas 的 `load-image-sized`。[Apple UIPasteControl](https://developer.apple.com/documentation/uikit/uipastecontrol) · [共用剪贴板示例](../bindings/mobile/consumer/image_clipboard.xr)

Android 回归使用 `embedded_android_ui_test --test_arg=--image-clipboard`，并传入 `--share-receiver-apk` 指定跨应用读取的 APK。iOS 用 `make_ios_consumer.py --image-clipboard` 生成工程，构建后用 `seed_image_clipboard_source.py` 在测试模拟器上安装第二个应用副本，再运行 `ImageClipboardUITests`。[iOS 测试图片来源](../bindings/mobile/verification/ios/seed_image_clipboard_source.py)

### 安全区和键盘避让

嵌入视图把系统栏、屏幕缺口和软键盘与自身相交的区域转成逻辑像素。`.xr` 的 `Window` 内容会在本地安全区内布局。如果 SwiftUI、UIKit 或 Android 宿主已经预留空间，XRack 只处理仍覆盖嵌入视图的部分。

停靠键盘会缩小可用内容区。包住输入控件的 `ScrollView` 可以把焦点带回可见区域。iOS 浮动键盘遮挡输入框时，适用的滚动容器可以临时移动内容，保留应用绑定的滚动位置。

SDK 消费示例的 `GeometryConsumer` 用顶部和底部锚点展示变化。Android 启动 `EmbeddedActivity` 时可传 `--ez xrack-geometry true`，加上 `--ez xrack-geometry-padded true` 验证由宿主预留安全区的布局。iOS 的 `XRackConsumer` scheme 使用 `--geometry` 和可选的 `--geometry-safe-host`。

## 嵌入页面的系统返回

Android 的 `XRackSurfaceView.handleBack()` 和 Swift 的 `XRackView.handleBack()` 处理一次返回。XRack 先处理当前编辑菜单和弹层，再尝试返回 `StackView` 的上一页。`close-on-escape: false` 的弹层和拒绝离页的 `leave-requested` 都会消费本次返回。根页返回 `false`，由原生宿主继续导航。

Android 13 起，宿主可在启用了系统预测返回的 Activity 中调用 `view.installSystemBack(activity) { activity.finishAfterTransition() }`。XRack 有可返回的目标时才注册回调。Android 14 起，栈内拖动会跟随手势轻微移动和缩放当前内容。取消手势会恢复显示，松手时只处理手势开始时的目标，再执行离页守卫。启用系统减少动态效果时，手势仍可返回。[Android BackAnimationCallback](https://developer.android.com/reference/android/window/OnBackAnimationCallback) · [设备示例](../examples/mobile-back/README.md)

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

iOS 可在 UIKit 导航栏的返回按钮中调用同一个入口。嵌入视图的无障碍容器也将 UIKit 的 `accessibilityPerformEscape()` 转交给 XRack。设置 `xrackView.edgeBackEnabled = true` 可启用视图起始边缘的手势，SwiftUI 对应 `XRackContent(component, edgeBackEnabled: true)`。栈内拖动会移动当前页，短滑或取消时页面复位，松手后才执行离页守卫。XRack 到达根页时，由外层 `UINavigationController` 处理它的交互式返回。[UIKit 手势优先级](https://developer.apple.com/documentation/uikit/uigesturerecognizerdelegate)

```swift
if !xrackView.handleBack() {
    navigationController?.popViewController(animated: true)
}
```

Android 消费示例支持 `--ez xrack-back true`，iOS 的 `XRackConsumer` 用 `--back` 测试导航按钮，用 `--edge-back` 测试边缘手势。两者使用同一个 `BackConsumer` 验证弹层优先、离页守卫和根页交还宿主。

## 系统外观和辅助功能偏好

嵌入视图会在宿主配置变化后重绘。`.xr` 窗口声明 `color-scheme: system;` 时，默认配色跟随宿主的深浅色。未声明 `layout-direction` 的界面使用 Android 应用语言或 UIKit 宿主视图的方向，局部容器仍可显式指定方向。Android 宿主应在应用 Manifest 中声明 `android:supportsRtl="true"`，让原生视图也随语言切换方向。

iOS 的 Dynamic Type 和 Android 的系统字体大小同时影响文字测量和绘制。Android 14 起，XRack 用系统的 sp 转换按字号缩放，小字和标题按各自的比例变大。早期 Android 版本按系统比例等比缩放。iOS 支持增强对比度、粗体文本、开关标签、按钮形状和无颜色区分设置。Android 12 起支持系统粗体文本，Android 14 起读取系统对比度。系统关闭动画或启用减少动态效果时，声明式属性动画和 `StackView` 过渡直接到达最终状态。[Android 字体缩放](https://developer.android.com/about/versions/14/features#non-linear-font-scaling)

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

## 屏幕常亮

在阅读、导航或其他需要持续显示的页面，Kotlin 用 `view.keepScreenAwake()` 取得请求，在主线程用 `close()` 释放。可以同时保留多个请求。视图离开窗口或所在窗口失去焦点时会暂停常亮，重新显示后仍有效的请求会继续生效。用 `XRackSurfaceView.close()` 关闭组件会释放该视图的全部请求。[Android 屏幕常亮](https://developer.android.com/develop/background-work/background-tasks/awake/screen-on)

UIKit 用 `view.keepScreenAwake()` 取得请求，在工作结束或页面离开时调用 `cancel()`。释放请求对象也会撤销请求。SDK 只在视图可见且场景活跃时应用常亮，最后一个有效请求失效后会恢复宿主原先的空闲计时器设置。SwiftUI 可以用 `XRackContent(component, keepsScreenAwake: reading)` 将请求跟随页面状态。[iOS 空闲计时器](https://developer.apple.com/documentation/uikit/uiapplication/isidletimerdisabled)

Android 设备回归用 `embedded_android_ui_test --test_arg=--screen-awake`，iOS 用 `make_ios_consumer.py --screen-awake` 生成 UIKit 和 SwiftUI 测试工程。用例覆盖多个请求、卸载视图、切换前后台与恢复宿主原有状态。

## 屏幕隐私

Android 宿主可在显示敏感页面前调用 `XRackScreenPrivacy.protect(window)`。它为指定窗口设置 Android 的 `FLAG_SECURE`。关闭最后一个 XRack 请求时会恢复窗口原有的安全标记。嵌入在对话框时传入该对话框的 `Window`。系统处理截屏、录屏、投屏和任务预览中的受保护窗口内容。[Android 窗口安全标记](https://developer.android.com/security/fraud-prevention/activities)

iOS 宿主可调用 `try view.setScreenPrivacyEnabled(true)`。XRack 在视图所属场景失活或 UIKit 报告屏幕录制、镜像时，用不透明内容盖住该 `XRackView`，并暂时隐藏其无障碍内容。场景恢复活动且捕获结束后移除遮罩。普通截图和系统捕获通知到达前的画面超出这个机制的保护范围。[Apple 任务切换器快照](https://developer.apple.com/library/archive/qa/qa1838/_index.html) [UIKit 捕获状态](https://developer.apple.com/documentation/uikit/uitraitcollection/scenecapturestate)

Rust 独立应用通过 `DesktopWindow::set_screen_privacy_enabled` 使用相同的系统机制。[移动端屏幕隐私示例](../examples/mobile-screen-privacy/)

## 构建和发布

### 从本地发布包验证接入

把独立 Kotlin／Gradle 示例复制到仓库之外，按上文放入共用 UI 示例。在 Android SDK 已配置的环境执行 `gradle -PxrackVersion=X.Y.Z assembleDebug`。验证本地暂存包时，可用 `-PxrackMavenRepository=<解压后的 maven 目录>` 指向 AAR 仓库，并通过 `xrackCompilerReleaseBase` 指向含同版本编译器归档和 SHA-256 文件的发布目录，支持 HTTPS 或本机回环 HTTP。APK 的设备用例使用 `embedded_android_ui_test --test_arg=--gradle-consumer`，会核对资源、双 ABI 原生库以及 Kotlin 宿主和 XRack 之间的读写。

把 iOS SDK ZIP 解压到独立目录，用 `make_ios_consumer.py --local-package <解压目录> --packaged-sdk --out <应用目录> --version X.Y.Z` 生成 Xcode 应用。运行 `PackagedSDKUITests` 可验证同一份 UI、组件内更新和 Swift 宿主读写。Gradle 与 Xcode 都从 SDK 产物使用版本匹配的 `xrackc`，消费项目可以直接在仓库外构建。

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

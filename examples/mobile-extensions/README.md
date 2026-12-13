# Order Desk：双端原生扩展示例

本地模拟器可验证页面多实例、原生控件、消息去重和后台任务回调。完整步骤、性能报告生成命令和设备验收项见[本地采样与真机清单](../../docs/mobile-validation.md)。

Android 使用 Kotlin 的 `XRackSurfaceView`，iOS 使用 Swift 的 `XRackView`。两个宿主加载同一份 [orders.xr](orders.xr)，在 `portal` 上放置系统按钮。按钮调用 `open-order`，参数为当前订单号。每次打开生成独立的 `OrderEntry.key`，两次进入同一订单可以保留不同的草稿。点击 **Previous visit** 逐层返回，根节点的返回键禁用。点击 **Toggle native button** 可以检查原生控件的显示和隐藏。

这里用 `StackLayout` 和重复的 `StackItem` 实现多实例。`visits` 和 `serial` 是应用维护的状态，可以通过 SDK 的 `saveState` 一起存取。示例没有改变 `StackView` 对路由 ID 的约束。`//examples/mobile-extensions:parity_test` 直接运行 AOT 与解释器，对照草稿、页面切换、无效参数和旋转时的状态。

## 构建和试用

从仓库根目录执行以下命令。Android 需要已启动的 ARM64 模拟器。替换命令里的设备编号。

```sh
bazel test //examples/mobile-extensions:parity_test
bazel build --config=android --config=mobile-sdk //examples/mobile-extensions:android_app
apk="$(realpath bazel-bin/examples/mobile-extensions/android_app.apk)"
bazel test //tools:mobile_extension_device_test --test_output=errors \
  --test_arg=--serial=emulator-5554 --test_arg="--package=$apk"
bazel run //bazel:adb -- -s emulator-5554 shell am start -W \
  -n dev.xrack.extensions/.OrdersActivity
```

iOS 使用 Apple Silicon Mac、Xcode 和 iOS 18.2 或更高版本的模拟器。示例打包命令从 Bazel 的 XCFramework 取模拟器库，使用同一份 Swift SDK 源码编译应用。实际发布请使用签名的设备包。

```sh
ipa="$PWD/.tools/OrderDesk.ipa"
bazel run --config=mobile-sdk //examples/mobile-extensions:ios_package -- "$ipa" \
  --check-services "$simulator_id"
bazel test //tools:mobile_extension_device_test --test_output=errors \
  --test_arg="--udid=$simulator_id" --test_arg="--package=$ipa" \
  --test_arg="--idb-python=$idb_python" --test_arg="--idb-companion=$idb_companion" \
  --test_arg="--idb-site-packages=$idb_site_packages"
xcrun simctl launch "$simulator_id" dev.xrack.extensions
```

## 注册原生控件

每个宿主自行持有注册表。每次挂载创建新的原生实例。事件直接调用宿主已有的 `invoke` 和属性接口。屏幕退出时调用句柄的 `close()`。工厂闭包请避免强引用持有视图的对象。

```kotlin
val plugins = XRackNativeViews()
plugins.register("repeat") { host ->
    XRackNativeContent(Button(host.context).apply {
        text = "Open same order"
        setOnClickListener { host.invoke("open-order", host.getValue("current-order")) }
    })
}
val handle = plugins.mount(view, "portal", "repeat")
```

```swift
let plugins = XRackNativeViews()
try plugins.register("repeat") { host in
    let button = UIButton(configuration: .filled())
    button.setTitle("Open same order", for: .normal)
    button.addAction(UIAction { [weak host] _ in
        guard let page = host?.component else { return }
        do { _ = try page.invoke("open-order", [page.value("current-order")]) }
        catch { print(error) }
    }, for: .touchUpInside)
    return XRackNativeContent(button)
}
let handle = try plugins.mount(view, anchor: "portal", provider: "repeat")
```

Android 宿主需要直接放在 `FrameLayout` 内。锚点用独立、唯一命名的矩形，保留其位置给原生视图。系统控件在 XRack 内容上方显示，使用平台自己的输入和无障碍。平移或矩形裁剪时保留控件的完整尺寸，仅可见部分接收触摸。隐藏、禁用、旋转、缩放、裁剪切过圆角或弹出菜单时暂停显示。请勿依赖任意着色器或与 XRack 图层交错排序。`onVisibility` 适合暂停设备服务，`onClose` 用于释放实例。宿主替换组件时清理旧挂载。

## 从通知或后台工作打开订单

应用负责接入推送服务、注册和更新设备令牌。`XRackDelivery` 只保留消息 ID 和路由，不保存凭据。Android 从 `RemoteMessage.data` 或点击通知的 Intent extras 读取 `xrack_id` 与 `xrack_route`。iOS 从 `userInfo` 读取同名字段。请按业务分别处理“收到消息”和“用户点击”，按当前账号的权限验证订单访问。示例只接受 `orders/` 后跟正整数。

```json
{"aps":{"alert":{"title":"Order update","body":"Open order"}},"xrack_id":"order-update-92","xrack_route":"orders/92"}
```

`XRackDeliveryInbox` 在应用私有目录保存待处理队列，最多 128 条。重复 ID 返回 false，已确认的最近 128 个 ID 也会去重。只允许确认队首，未确认的事件在进程恢复后可重新消费。业务操作必须幂等。每个进程只使用一个消费者。Android 可在已有的 FCM 宿主中从协程执行：

```kotlin
val event = XRackDelivery.fromPush(message.data, message.messageId) ?: return
inbox.enqueue(event)
```

iOS 的 [OrdersApp.swift](OrdersApp.swift) 演示后台通知的处理。Apple 真机需配置推送能力和服务端。Android 点击回调和 iOS 模拟注入示例：

```sh
bazel run //bazel:adb -- -s emulator-5554 shell am start -W \
  -n dev.xrack.extensions/.OrdersActivity --es xrack_id test-92 --es xrack_route orders/92
echo '{"aps":{"alert":"Order update"},"xrack_id":"test-92","xrack_route":"orders/92"}' \
  | xcrun simctl push "$simulator_id" dev.xrack.extensions -
```

Android 的 [RefreshOrders](OrdersActivity.kt) 演示 `XRackBackgroundJob`。把服务声明在宿主的 Manifest 中，以 `android.permission.BIND_JOB_SERVICE` 保护。`schedule` 的 id 由应用分配，`execute` 在 IO 调度器上运行，返回 false 请求重试。宿主使用网络约束时声明 `ACCESS_NETWORK_STATE`。冷启动传 `--ez refresh true` 可提交演示任务。

iOS 在应用启动期间注册 `XRackBackgroundRefresh.register("dev.example.orders.refresh") { ... }`，然后执行 `try XRackBackgroundRefresh.schedule("dev.example.orders.refresh")`。开启 Background Fetch 并把相同 ID 写进 `BGTaskSchedulerPermittedIdentifiers`。系统决定执行时间，工作闭包应主动检查取消并在过期时退出。两个平台的后台任务均不能保证按时执行。

[FCM 消息入口](https://firebase.google.com/docs/cloud-messaging/android/receive-messages) · [APNs 注册](https://developer.apple.com/documentation/usernotifications/registering-your-app-with-apns) · [Android JobService](https://developer.android.com/reference/android/app/job/JobService) · [Apple 后台任务](https://developer.apple.com/documentation/backgroundtasks/using-background-tasks-to-update-your-app)

## 帧采样与设备插件

使用 `//tools:order_profile` 自动启动采样模式（Android 使用 `--ez profile-orders true`，iOS 使用 `--profile-orders`）。示例交替打开和返回订单 72 次。工具校验提交状态和阶段总和，导出 CSV，再用 `--compare` 生成离线 HTML。详见[帧采样](../../docs/mobile-validation.md#帧采样)。

- 给宿主的 `frameProfiler` 赋值 `XRackFrameProfiler()`。`summary()` 提供最近 600 次成功宿主回调的样本数、提交次数、超预算次数、P50/P95 和最大耗时，单位为毫秒。可按设备刷新率传入 `budgetMs`，例如 120 Hz 使用 `1000.0 / 120`。这里测量 UI 线程的同步工作，包括提交等待。GPU 完成时间和屏幕呈现时间需要独立测量。设置为 `null` 或 `nil` 停止采样。
- 获得相机授权后，从工厂返回 Android 的 `XRackCameraPreview.content(host.context, onError = { ... })`，或 iOS 的 `try XRackCameraPreview.content()`。宿主声明 `CAMERA` 或 `NSCameraUsageDescription`。预览在视图隐藏时停止，不录制视频。
- `XRackVoiceJitterBuffer` 每个远端流一个实例，串行使用。`offer` 接受 48 kHz 单声道、每帧 480 个浮点采样的数据。按播放时钟每 10 ms 调用 `nextFrame()` 并送到 `XRackVoicePlayback`。默认预缓冲三帧，拒绝迟到和重复帧，丢包时补静音。新流调用 `reset()`。连接、加密、编解码、回声消除和网络时钟同步由实时通信层负责。
- Android 确认 `XRackBluetooth.permissions()` 已获授权后，前台收集 `XRackBluetooth.advertisements(context)`。Android 12 及以上需声明蓝牙扫描及连接权限，旧系统需适用的蓝牙权限和前台定位授权。iOS 配置 `NSBluetoothAlwaysUsageDescription`，保留 `XRackBluetooth` 实例并使用 `for try await` 读取 `advertisements()`。限定扫描时间，离开页面取消扫描。当前提供设备发现和信号强度。
- `XRackSystemDestinations.showLocation` 将坐标交给地图应用。`manageSubscriptions` 打开 App Store 或 Google Play 的订阅管理界面。用户操作必须由宿主显式触发。打开商店不代表购买成功，付费权益仍需通过相应商店的交易流程验证。

## 实物订单的托管收银台

`XRackHostedCheckout` 使用业务服务端为单笔订单生成的 HTTPS 收银台地址和唯一 HTTPS 回跳地址。将可信收银台域名固定在应用配置内。回跳地址使用应用已关联的域名。不要根据外部链接自行构造待处理订单。

```kotlin
val checkout = XRackHostedCheckout(orderID, trustedCheckoutHost, checkoutURL, returnURL)
// 仅在用户点击支付时调用。
checkout.open(activity)
// 收到关联链接时，已知回跳地址只匹配一次。
checkout.takeStatusRequest(incoming)?.let { order -> refreshFromServer(order) }
```

```swift
let checkout = try XRackHostedCheckout(order: orderID, checkoutHost: trustedCheckoutHost,
    checkoutURL: checkoutURL, returnURL: returnURL)
// 仅在用户点击支付时调用。
let opened = try await checkout.open()
if let order = checkout.takeStatusRequest(incoming) {
    try await refreshFromServer(order)
}
```

该对象只在内存中保存待查询的订单。重启后应从业务服务端恢复会话。调用 `cancel()` 只会使本地回跳失效。回跳不会授予权益，服务端应独立查询、验签并幂等处理支付结果。参见 [Stripe 的履约说明](https://docs.stripe.com/checkout/fulfillment)。数字商品的商店内购买与收据验证仍需接入各自商店的 SDK。

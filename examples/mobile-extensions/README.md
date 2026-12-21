# Order Desk on Android and iOS

Run Order Desk on an Android emulator or iOS simulator to check repeated page visits, native controls, message deduplication and background callbacks. See [mobile validation](../../docs/mobile-validation.md) for performance reports and checks on physical devices.

The Kotlin host uses `XRackSurfaceView` and the Swift host uses `XRackView`. Both load [orders.xr](orders.xr) and mount a native button over `portal`. The button calls `open-order` with the current order number. A distinct `OrderEntry.key` preserves a draft for each visit, even for repeated visits to one order. **Previous visit** returns to the preceding draft and is disabled at the root. **Toggle native button** shows or hides the native view.

The example uses repeated `StackItem` children in `StackLayout`. The app owns `visits` and `serial` and can persist them together with `saveState`. `StackView` route ID rules remain unchanged. Run `//examples/mobile-extensions:parity_test` to compare draft retention, navigation, invalid inputs and rotation on AOT and the interpreter.

## Build and run

Execute the following command from the root directory of the repository. For Android, a running ARM64 simulator is required. Replace the device number in the command.

```sh
bazel test //examples/mobile-extensions:parity_test
bazel build --config=android --config=mobile-sdk //examples/mobile-extensions:android_app
apk="$(realpath bazel-bin/examples/mobile-extensions/android_app.apk)"
bazel test //tools:mobile_extension_device_test --test_output=errors \
  --test_arg=--serial=emulator-5554 --test_arg="--package=$apk"
bazel run //bazel:adb -- -s emulator-5554 shell am start -W \
  -n dev.xrack.extensions/.OrdersActivity
```

iOS uses Apple Silicon Macs, Xcode, and a simulator running iOS 18.2 or later. The example packaging command retrieves the simulator libraries from Bazel's XCFramework and compiles the application using the same Swift SDK source code. For actual release, please use a signed device package.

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

## Register a native control

Each host maintains its own registry. A new native instance is created each time it is mounted. Events directly call the existing `invoke` and property interfaces of the host. The `close()` of the handle is called when the screen exits. Avoid holding views with strong references in factory closures.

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

The Android host needs to be placed directly within `FrameLayout`. Anchors should be represented as independent, uniquely named rectangles, and their positions should be reserved for the native view. System controls will be displayed above the XRack content, using the platform's own input and accessibility features. When panning or cropping with rectangles, the complete dimensions of the controls should be preserved, with only the visible parts being responsive to touch. Controls can be paused when hidden, disabled, rotated, scaled, or cropped with rounded corners or popups. Do not rely on any shaders or interleave sorting with XRack layers. `onVisibility` is suitable for pausing device services, while `onClose` is used for releasing instances. When replacing the host component, clean up any old mounts.

## Open an order from a notification or background job

The application is responsible for accessing the push service, registering, and updating device tokens. `XRackDelivery` only retains the message ID and routing information, without saving credentials. Android reads `xrack_id` and `xrack_route` from the Intent extras of the click notification from `RemoteMessage.data`. iOS reads the same name fields from `userInfo`. Please handle "Message Received" and "User Click" separately according to the business requirements, and verify order access based on the current account's permissions. The example only accepts `orders/` followed by a positive integer.

```json
{"aps":{"alert":{"title":"Order update","body":"Open order"}},"xrack_id":"order-update-92","xrack_route":"orders/92"}
```

`XRackDeliveryInbox` saves pending queues in the application's private directory, with a maximum of 128 items. Duplicate IDs are returned as false, and the last 128 confirmed IDs will also be deduplicated. Only the head of the queue can be confirmed. Unconfirmed events can be re-consumed after the process resumes. Business operations must be idempic. Each process uses only one consumer. Android can execute from coroutines in the existing FCM host:

```kotlin
val event = XRackDelivery.fromPush(message.data, message.messageId) ?: return
inbox.enqueue(event)
```

iOS [OrdersApp.swift](OrdersApp.swift) demonstration of background notification processing. Apple physical devices need to be configured with push capabilities and server capabilities. Android click callback and iOS simulation injection example:

```sh
bazel run //bazel:adb -- -s emulator-5554 shell am start -W \
  -n dev.xrack.extensions/.OrdersActivity --es xrack_id test-92 --es xrack_route orders/92
echo '{"aps":{"alert":"Order update"},"xrack_id":"test-92","xrack_route":"orders/92"}' \
  | xcrun simctl push "$simulator_id" dev.xrack.extensions -
```

In Android, demonstrate [RefreshOrders](OrdersActivity.kt) and `XRackBackgroundJob`. Declare the service in the host's Manifest, and protect it with `android.permission.BIND_JOB_SERVICE`. The id of `schedule` is assigned by the application. `execute` runs on the IO scheduler, and a false return value triggers a retry. Declare `ACCESS_NETWORK_STATE` when the host uses network constraints. Cold start can be submitted for demonstration tasks via `--ez refresh true`.

On iOS, `XRackBackgroundRefresh.register("dev.example.orders.refresh") { ... }` is registered during the application startup process, followed by the execution of `try XRackBackgroundRefresh.schedule("dev.example.orders.refresh")`. Background Fetch is enabled, and the same ID is written into `BGTaskSchedulerPermittedIdentifiers`. The system determines the execution time. The work closure should actively check for cancellation and exit when the time expires. Both platforms' background tasks cannot be guaranteed to be executed on time.

[FCM Message Entry](https://firebase.google.com/docs/cloud-messaging/android/receive-messages) · [APNs registration](https://developer.apple.com/documentation/usernotifications/registering-your-app-with-apns) · [Android JobService](https://developer.android.com/reference/android/app/job/JobService) · [Apple Background Tasks](https://developer.apple.com/documentation/backgroundtasks/using-background-tasks-to-update-your-app)

## Frame sampling and device plugins

Use `//tools:order_profile` to automatically start the sampling mode (Android uses `--ez profile-orders true`, and iOS uses `--profile-orders`). The example demonstrates alternating opening and closing of the order 72 times. The tool verifies the submission status and the total number of stages. Then, export the CSV file, and use `--compare` to generate an offline HTML file. For more details, see [Frame sampling](../../docs/mobile-validation.md#frame-sampling).

- Assign the value `XRackFrameProfiler()` to the host's `frameProfiler`. `summary()` provides information such as the number of samples in the last 600 successful host callbacks, the number of submissions, the number of submissions exceeding the budget, P50/P95, and the maximum time consumption, all measured in milliseconds. The value `budgetMs` can be input based on the refresh rate of the device, for example, 120 Hz, using `1000.0 / 120`. This measures the synchronization work of the UI thread, including submission wait times. The completion time of the GPU and the screen rendering time need to be measured separately. Set it to `null` or `nil` to stop sampling.
- After obtaining the camera license, return the `XRackCameraPreview.content(host.context, onError = { ... })` from the factory to Android, or the `try XRackCameraPreview.content()` for iOS. The host declares `CAMERA` or `NSCameraUsageDescription`. The preview stops when the view is hidden, and no video is recorded.
- `XRackVoiceJitterBuffer`: Each remote stream has its own instance, used in serial mode. `offer`: Accepts 48 kHz monaural audio, with 480 floating-point samples per frame. `nextFrame()` is called every 10 ms according to the playback clock and sent to `XRackVoicePlayback`. Three frames are pre-buffered by default, late frames and duplicate frames are rejected, and silence is added when packets are lost. The new stream calls `reset()`. Connection, encryption, codec processing, echo cancellation, and network clock synchronization are handled by the real-time communication layer.
- After confirming that `XRackBluetooth.permissions()` is authorized, the instance `XRackBluetooth.advertisements(context)` is collected in the foreground. For Android 12 and higher versions, it is necessary to declare Bluetooth scanning and connection permissions. For older systems, Bluetooth permissions and foreground positioning authorization are required. On iOS, `NSBluetoothAlwaysUsageDescription` is configured, `XRackBluetooth` instances are retained, and `for try await` is used to read `advertisements()`. The scanning time is limited, and the scan is canceled when the page is left. Currently, device discovery and signal strength are provided.
- `XRackSystemDestinations.showLocation` submits the coordinates to the map application. `manageSubscriptions` opens the subscription management interface in the App Store or Google Play. User operations must be explicitly triggered by the host. Opening the store does not mean the purchase is successful. The payment entitlement still needs to be verified through the corresponding store's transaction process.

## Hosted checkout for physical goods

`XRackHostedCheckout` uses the HTTPS checkout URL and unique HTTPS redirect URL generated by the business server for each order. The trusted checkout domain name should be fixed within the application configuration. The redirect URL uses the domain name associated with the application. Do not construct pending orders based on external links.

```kotlin
val checkout = XRackHostedCheckout(orderID, trustedCheckoutHost, checkoutURL, returnURL)
// Called only when the user clicks to make a payment.
checkout.open(activity)
// When the associated link is received, the known bounce address is only matched once.
checkout.takeStatusRequest(incoming)?.let { order -> refreshFromServer(order) }
```

```swift
let checkout = try XRackHostedCheckout(order: orderID, checkoutHost: trustedCheckoutHost,
    checkoutURL: checkoutURL, returnURL: returnURL)
// Called only when the user clicks to make a payment.
let opened = try await checkout.open()
if let order = checkout.takeStatusRequest(incoming) {
    try await refreshFromServer(order)
}
```

This object only stores the orders to be queried in memory. After a restart, the session should be restored from the business server. Calling `cancel()` will only make the local rollback ineffective. The rollback does not grant any privileges. The server should independently query, verify signatures, and handle payment results in an identical manner. See [Stripe's terms of performance description](https://docs.stripe.com/checkout/fulfillment) for more details. For the purchase of digital products within a store, as well as verifying receipts, it is still necessary to integrate the SDKs of each respective store.

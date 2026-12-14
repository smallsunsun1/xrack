# Firebase Messaging for an XRack host

This adapter is optional. The core AAR and Order Desk do not initialize Firebase or contact an external project. The host owns the Firebase configuration, account lifecycle, notification permissions, service registration and authenticated backend.

In a Bazel app that already imports Firebase, build the [adapter](../../../../platforms/android/firebase/XRackFirebaseMessagingService.kt) with the same Android dependency graph.

```python
load("@xrack//bindings/sdk/android/firebase:firebase.bzl", "xrack_firebase_adapter")

xrack_firebase_adapter(
    name = "push",
    sdk = ":xrack_mobile",
    messaging = "@maven//:com_google_firebase_firebase_messaging",
    coroutines = "@maven//:org_jetbrains_kotlinx_kotlinx_coroutines_core_jvm",
)
```

For Gradle, add the Kotlin source to the app module alongside the XRack AAR and Firebase Messaging dependency. The adapter has been compile-checked with Messaging 25.1.3 and 26.0.3. Use the [Firebase Android setup guide](https://firebase.google.com/docs/cloud-messaging/android/client) for your project.

Create one concrete service. Implement `tokenChanged(token)` for legacy registration tokens, `registrationChanged(installationId, registered)` for installation lifecycle events and `requestSync()` for missing messages or local persistence errors. They are distinct identifiers. Keep the callbacks short. For example, enqueue an authenticated sync job with `XRackBackgroundJob.schedule` and read the current account and registration in that job. Reconcile on sign-in as well as rotation. Never log tokens or bundle a server credential.

```xml
<service android:name=".OrderMessagingService" android:exported="false">
    <intent-filter>
        <action android:name="com.google.firebase.MESSAGING_EVENT" />
    </intent-filter>
</service>
```

A data payload carries a stable `xrack_id` and an application-defined `xrack_route`. When the ID is omitted the adapter uses the FCM message ID. For messages opened from the system tray, also pass the notification extras from both `onCreate` and `onNewIntent` to the same inbox. See [Firebase message delivery](https://firebase.google.com/docs/cloud-messaging/android/receive-messages).

```kotlin
// In an AndroidX ComponentActivity, with lifecycle-runtime-ktx and kotlinx.coroutines.launch.
val inbox = XRackDeliveryInbox(this)
lifecycleScope.launch {
    repeatOnLifecycle(Lifecycle.State.RESUMED) {
        inbox.consume { event ->
            // Reject unknown routes. Check account access before displaying data.
            if (event.route.matches(Regex("orders/[1-9][0-9]{0,17}"))) {
                val number = event.route.substringAfter('/')
                view.invoke("open-order", XRackValue.String(number))
            }
        }
    }
}
```

The inbox is shared within one app process. Use a single active consumer. Successful handler return acknowledges the head, including an intentionally rejected route. A thrown exception leaves the item queued. Restart the collector on recoverable failure. The foreground listener receives an initial wake and wakes again on durable writes even if the activity never paused. Use idempotent business operations since a process can die between side effects and acknowledgement.

See the [device checklist](../../../../docs/mobile-validation.md) before deployment.

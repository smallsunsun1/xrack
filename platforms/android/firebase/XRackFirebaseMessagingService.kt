package dev.xrack.platform.firebase

import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import dev.xrack.platform.XRackDelivery
import dev.xrack.platform.XRackDeliveryInbox
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.runBlocking

/**
 * Optional adapter for a host using Firebase Messaging. Register one concrete subclass
 * in the host's manifest. Keep work limited to durable local writes on this worker.
 */
abstract class XRackFirebaseMessagingService : FirebaseMessagingService() {
    /** Schedule a backend token update using the app's account and authenticated client. */
    protected abstract fun tokenChanged(token: String)

    /** The installation ID is distinct from a legacy registration token. */
    protected abstract fun registrationChanged(installationId: String, registered: Boolean)

    /** Schedule an authoritative refresh on missing messages or a local persistence failure. */
    protected abstract fun requestSync()

    @Suppress("OVERRIDE_DEPRECATION") // Also accept the legacy token delivered during migration.
    final override fun onNewToken(token: String) {
        if (token.isNotBlank()) tokenChanged(token)
    }

    final override fun onRegistered(installationId: String) = registrationChanged(installationId, true)

    final override fun onUnregistered(installationId: String) = registrationChanged(installationId, false)

    final override fun onDeletedMessages() = requestSync()

    final override fun onMessageReceived(message: RemoteMessage) {
        val delivery = XRackDelivery.fromPush(message.data, message.messageId) ?: return
        try {
            // FCM can release the service as soon as onMessageReceived returns.
            runBlocking(Dispatchers.IO) { XRackDeliveryInbox(this@XRackFirebaseMessagingService).enqueue(delivery) }
        } catch (_: Exception) {
            requestSync()
        }
    }
}

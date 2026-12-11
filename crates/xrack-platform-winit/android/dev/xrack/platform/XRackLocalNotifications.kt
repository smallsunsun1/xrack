package dev.xrack.platform

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings as AndroidSettings
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.withContext

/** System reminders for an app embedding XRack in its own Activity. */
object XRackLocalNotifications {
    data class Request(
        val id: String,
        val title: String,
        val body: String,
        val route: String = "",
        val delayMillis: Long = 0L,
    )

    /** A foreground operation selected by the user in the system notification. */
    data class Action(val title: String, val route: String)

    data class Activation(val id: String, val route: String)

    enum class ReminderChannel { NOT_CREATED, ENABLED, BLOCKED }

    data class Settings(val appEnabled: Boolean, val reminderChannel: ReminderChannel) {
        val remindersEnabled: Boolean get() = appEnabled && reminderChannel != ReminderChannel.BLOCKED
    }

    private const val ACTION = "dev.xrack.platform.OPEN_LOCAL_NOTIFICATION"
    private const val ID = "dev.xrack.platform.notification.id"
    private const val ROUTE = "dev.xrack.platform.notification.route"

    /** Android 13 and up require the host to request POST_NOTIFICATIONS. */
    fun isEnabled(context: Context): Boolean = settings(context).remindersEnabled

    fun settings(context: Context): Settings = XRackNotifications.settingsForHost(context)

    /** Refresh application and channel settings each time the Activity becomes active. */
    fun observeSettings(activity: Activity): Flow<Settings> =
        observeActiveActivity(activity) { settings(activity) }

    /** Open the settings needed to enable reminders for this app. */
    fun openSettings(activity: Activity): Boolean {
        val current = settings(activity)
        if (current.appEnabled && current.reminderChannel != ReminderChannel.NOT_CREATED) {
            val channel = Intent(AndroidSettings.ACTION_CHANNEL_NOTIFICATION_SETTINGS)
                .putExtra(AndroidSettings.EXTRA_APP_PACKAGE, activity.packageName)
                .putExtra(AndroidSettings.EXTRA_CHANNEL_ID, XRackNotifications.CHANNEL)
            if (XRackAppLinks.launch(activity, channel)) return true
        }
        return XRackAppLinks.launch(activity, Intent(AndroidSettings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(AndroidSettings.EXTRA_APP_PACKAGE, activity.packageName))
    }

    /** A pending reminder with the same ID is replaced. Delivery can be deferred by Android. */
    suspend fun schedule(activity: Activity, request: Request) =
        schedule(activity, request, documentUri = null)

    /** Targets the root of a document task identified by its original Intent data URI. */
    suspend fun schedule(activity: Activity, request: Request, documentUri: Uri?) =
        scheduleWithActions(activity, request, emptyList(), documentUri)

    /** Add buttons that each open the host with the supplied route. */
    suspend fun scheduleWithActions(
        activity: Activity, request: Request, actions: List<Action>, documentUri: Uri? = null,
    ) {
        require(request.id.isNotBlank()) { "A notification ID is required." }
        require(request.title.isNotBlank()) { "A notification title is required." }
        require(request.delayMillis >= 0L) { "The notification delay must be nonnegative." }
        require(documentUri == null || documentUri.isAbsolute) { "The document URI must be absolute." }
        val buttonActions = actions.toList()
        validateActions(buttonActions)
        withContext(Dispatchers.IO) {
            XRackNotifications.scheduleForHost(activity, request, documentUri, buttonActions)
        }
    }

    internal fun validateActions(actions: List<Action>) {
        require(actions.size <= 3) { "A notification can show up to three actions." }
        require(actions.all { it.title.isNotBlank() && it.route.isNotBlank() }) {
            "Each notification action requires a title and a route."
        }
    }

    /** Removes a pending reminder and any visible notification with this ID. */
    suspend fun cancel(context: Context, id: String) {
        withContext(Dispatchers.IO) { XRackNotifications.cancel(context, id) }
    }

    /** Read both the Activity's launch intent and any intent received by onNewIntent. */
    fun activation(intent: Intent?): Activation? {
        if (intent?.action != ACTION) return null
        val id = intent.getStringExtra(ID)?.takeIf { it.isNotBlank() } ?: return null
        return Activation(id, intent.getStringExtra(ROUTE).orEmpty())
    }

    internal fun markActivation(intent: Intent, id: String, route: String) {
        intent.setAction(ACTION).putExtra(ID, id).putExtra(ROUTE, route)
    }
}

package dev.xrack.platform

import android.app.Activity
import android.app.AlarmManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
import android.util.Log
import java.util.UUID
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.json.JSONException
import org.json.JSONObject

/** Lets Android deliver a reminder after the activity or process exits. */
class XRackNotifications : BroadcastReceiver() {
    private data class Reminder(
        val generation: String, val dueAt: Long, val activity: String,
        val title: String, val body: String, val route: String, val hostActivation: Boolean,
    ) {
        fun encode() = JSONObject().put("generation", generation).put("dueAt", dueAt)
            .put("activity", activity).put("title", title).put("body", body).put("route", route)
            .put("hostActivation", hostActivation).toString()

        companion object {
            fun decode(value: String?): Reminder? {
                if (value == null || !value.startsWith('{')) return null
                return try {
                    val json = JSONObject(value)
                    Reminder(json.getString("generation"), json.getLong("dueAt"),
                        json.getString("activity"), json.getString("title"),
                        json.getString("body"), json.getString("route"),
                        json.optBoolean("hostActivation"))
                } catch (_: JSONException) {
                    Log.w(TAG, "Could not read a saved reminder")
                    null
                }
            }
        }
    }

    companion object {
        private const val TAG = "XRackReminders"
        internal const val CHANNEL = "xrack.reminders"
        private const val ACTION = "dev.xrack.platform.LOCAL_NOTIFICATION"
        private const val IMMUTABLE = PendingIntent.FLAG_IMMUTABLE
        private val recordsLock = Any()

        @JvmStatic
        fun enabled(context: Context) = notifications(context).areNotificationsEnabled()

        @JvmStatic
        fun schedule(activity: Activity, id: String, title: String, body: String, route: String, delay: Long) {
            schedule(activity, XRackLocalNotifications.Request(id, title, body, route, delay), hostActivation = false)
        }

        internal fun scheduleForHost(activity: Activity, request: XRackLocalNotifications.Request) {
            schedule(activity, request, hostActivation = true)
        }

        internal fun settingsForHost(context: Context): XRackLocalNotifications.Settings {
            val manager = notifications(context)
            val channel = when (manager.getNotificationChannel(CHANNEL)?.importance) {
                null -> XRackLocalNotifications.ReminderChannel.NOT_CREATED
                NotificationManager.IMPORTANCE_NONE -> XRackLocalNotifications.ReminderChannel.BLOCKED
                else -> XRackLocalNotifications.ReminderChannel.ENABLED
            }
            return XRackLocalNotifications.Settings(manager.areNotificationsEnabled(), channel)
        }

        private fun schedule(
            activity: Activity, request: XRackLocalNotifications.Request, hostActivation: Boolean,
        ) {
            val (id, title, body, route, delay) = request
            synchronized(recordsLock) {
                val notifications = notifications(activity)
                notifications.createNotificationChannel(NotificationChannel(
                    CHANNEL, activity.getString(R.string.xrack_reminders), NotificationManager.IMPORTANCE_DEFAULT,
                ))
                check(notifications.areNotificationsEnabled() &&
                    notifications.getNotificationChannel(CHANNEL).importance != NotificationManager.IMPORTANCE_NONE
                ) { "XRack reminders are disabled in Android notification settings." }
                val records = records(activity)
                val previous = records.getString(id, null)
                val activityName = activity.javaClass.name
                if (delay == 0L) {
                    removeAlarm(activity, id, previous)
                    show(activity, id, title, body, openReminder(activity, id, activityName, route, hostActivation))
                    return
                }
                val deadline = Math.addExact(SystemClock.elapsedRealtime(), delay)
                val reminder = Reminder(UUID.randomUUID().toString(),
                    Math.addExact(System.currentTimeMillis(), delay), activityName, title, body, route, hostActivation)
                val encoded = reminder.encode()
                arm(activity, id, reminder.generation, AlarmManager.ELAPSED_REALTIME_WAKEUP, deadline)
                if (!records.edit().putString(id, encoded).commit()) {
                    records.edit().putString(id, previous).apply()
                    cancelAlarm(activity, id, reminder.generation)
                    error("Could not save the Android reminder.")
                }
                cancelAlarm(activity, id, generation(previous))
            }
        }

        @JvmStatic
        fun cancel(context: Context, id: String) {
            synchronized(recordsLock) {
                removeAlarm(context, id, records(context).getString(id, null))
                notifications(context).cancel(id, 0)
            }
        }

        private fun notifications(context: Context) =
            checkNotNull(context.getSystemService(NotificationManager::class.java))

        private fun alarms(context: Context) = checkNotNull(context.getSystemService(AlarmManager::class.java))

        private fun removeAlarm(context: Context, id: String, previous: String?) {
            if (previous == null) return
            val records = records(context)
            if (!records.edit().remove(id).commit()) {
                records.edit().putString(id, previous).apply()
                error("Could not remove the Android reminder.")
            }
            cancelAlarm(context, id, generation(previous))
        }

        private fun generation(value: String?) = Reminder.decode(value)?.generation ?: value

        private fun arm(context: Context, id: String, generation: String, clock: Int, deadline: Long) {
            val delivery = alarmIntent(context, id, generation).putExtra("id", id)
            val alarm = PendingIntent.getBroadcast(context, 0, delivery, IMMUTABLE)
            try {
                alarms(context).setAndAllowWhileIdle(clock, deadline, alarm)
            } catch (error: RuntimeException) {
                alarm.cancel()
                throw error
            }
        }

        private fun existingAlarm(context: Context, id: String, generation: String?): PendingIntent? =
            generation?.let { PendingIntent.getBroadcast(
                context, 0, alarmIntent(context, id, it), IMMUTABLE or PendingIntent.FLAG_NO_CREATE,
            ) }

        private fun cancelAlarm(context: Context, id: String, generation: String?) {
            existingAlarm(context, id, generation)?.let { alarm ->
                alarms(context).cancel(alarm)
                alarm.cancel()
            }
        }

        private fun alarmIntent(context: Context, id: String, generation: String) =
            Intent(context, XRackNotifications::class.java).setAction(ACTION).setData(
                Uri.Builder().scheme("xrack-reminder").authority(context.packageName)
                    .appendPath(id).appendPath(generation).build()
            )

        private fun records(context: Context) = context.getSharedPreferences("xrack-reminders", Context.MODE_PRIVATE)

        private fun restore(context: Context) {
            synchronized(recordsLock) {
                for ((id, value) in records(context).all) {
                    val reminder = Reminder.decode(value as? String) ?: continue
                    if (existingAlarm(context, id, reminder.generation) != null) continue
                    try {
                        // Uptime starts over after reboot. Expired alarms are due now.
                        arm(context, id, reminder.generation, AlarmManager.RTC_WAKEUP, reminder.dueAt)
                    } catch (error: RuntimeException) {
                        Log.e(TAG, "Could not restore an Android reminder", error)
                    }
                }
            }
        }

        private fun openReminder(
            context: Context, id: String, activity: String, route: String, hostActivation: Boolean,
        ): PendingIntent {
            val intent = Intent().setClassName(context, activity).addFlags(
                Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP
            )
            when {
                hostActivation -> XRackLocalNotifications.markActivation(intent, id, route)
                route.isEmpty() -> intent.action = Intent.ACTION_MAIN
                else -> intent.setAction(Intent.ACTION_VIEW).setData(Uri.parse(route))
            }
            intent.addCategory("dev.xrack.notification.$id")
            return PendingIntent.getActivity(context, 0, intent, IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }

        private fun show(context: Context, id: String, title: String?, body: String?, tap: PendingIntent?) {
            val notification = Notification.Builder(context, CHANNEL)
                .setSmallIcon(android.R.drawable.ic_popup_reminder)
                .setContentTitle(title)
                .setContentText(body)
                .setStyle(Notification.BigTextStyle().bigText(body))
                .setContentIntent(tap)
                .setAutoCancel(true)
                .build()
            notifications(context).notify(id, 0, notification)
        }
    }

    @Suppress("DEPRECATION")
    override fun onReceive(context: Context, delivery: Intent) {
        if (delivery.action == Intent.ACTION_BOOT_COMPLETED) {
            val pending = goAsync()
            val application = context.applicationContext
            CoroutineScope(Dispatchers.IO).launch {
                try { restore(application) } finally { pending.finish() }
            }
            return
        }
        if (delivery.action != ACTION) return
        val id = delivery.getStringExtra("id") ?: return
        val generation = delivery.data?.lastPathSegment ?: return
        synchronized(recordsLock) {
            val records = records(context)
            cancelAlarm(context, id, generation)
            val stored = records.getString(id, null)
            val reminder = Reminder.decode(stored)
            if (generation != (reminder?.generation ?: stored)) return
            if (enabled(context)) {
                if (reminder == null) {
                    // Alarms scheduled by older versions carry their content in the intent.
                    show(context, id, delivery.getStringExtra("title"), delivery.getStringExtra("body"),
                        delivery.getParcelableExtra("tap"))
                } else {
                    show(context, id, reminder.title, reminder.body,
                        openReminder(context, id, reminder.activity, reminder.route, reminder.hostActivation))
                }
            }
            if (!records.edit().remove(id).commit()) Log.e(TAG, "Could not retire a delivered Android reminder")
        }
    }
}

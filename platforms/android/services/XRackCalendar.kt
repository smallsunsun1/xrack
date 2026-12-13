package dev.xrack.platform

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.provider.CalendarContract
import android.provider.CalendarContract.Events
import androidx.annotation.MainThread
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneOffset

/** An editable event draft shared with the user's calendar app. */
class XRackCalendarEvent internal constructor(
    val title: String,
    val location: String,
    val notes: String,
    internal val start: Long,
    internal val end: Long,
    internal val allDay: Boolean,
) {
    init {
        require(title.isNotBlank()) { "The calendar event needs a title." }
        require(end > start) { "The calendar event must end after it begins." }
    }

    companion object {
        fun timed(
            title: String, start: Instant, end: Instant,
            location: String = "", notes: String = "",
        ): XRackCalendarEvent =
            XRackCalendarEvent(title, location, notes, start.toEpochMilli(), end.toEpochMilli(), false)

        /** The last date is excluded. The dates do not depend on the device time zone. */
        fun allDay(
            title: String, start: LocalDate, endExclusive: LocalDate,
            location: String = "", notes: String = "",
        ): XRackCalendarEvent =
            XRackCalendarEvent(title, location, notes, civilDay(start), civilDay(endExclusive), true)

        private fun civilDay(value: LocalDate): Long {
            require(value.year in 1..9999) { "Calendar dates require a Gregorian year from 1 to 9999." }
            return value.year * 10000L + value.monthValue * 100L + value.dayOfMonth
        }
    }
}

/** Hands event creation to a calendar app without requesting calendar permissions. */
object XRackCalendar {
    private const val EVENT_DIRECTORY_TYPE = "vnd.android.cursor.dir/event"

    /** Returns true when Android opens the editor, or false if there is no compatible app. */
    @MainThread
    fun editEvent(activity: Activity, draft: XRackCalendarEvent): Boolean {
        check(!activity.isFinishing && !activity.isDestroyed && activity.window.decorView.hasWindowFocus()) {
            "Calendar editing requires a focused Android Activity."
        }
        val target = Intent(Intent.ACTION_INSERT).setDataAndType(Events.CONTENT_URI, EVENT_DIRECTORY_TYPE).apply {
            putExtra(Events.TITLE, draft.title)
            if (draft.location.isNotEmpty()) putExtra(Events.EVENT_LOCATION, draft.location)
            if (draft.notes.isNotEmpty()) putExtra(Events.DESCRIPTION, draft.notes)
            putExtra(CalendarContract.EXTRA_EVENT_ALL_DAY, draft.allDay)
            putExtra(CalendarContract.EXTRA_EVENT_BEGIN_TIME, millis(draft.start, draft.allDay))
            putExtra(CalendarContract.EXTRA_EVENT_END_TIME, millis(draft.end, draft.allDay))
        }
        return try {
            activity.startActivity(target)
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }

    private fun millis(value: Long, allDay: Boolean): Long {
        if (!allDay) return value
        val date = LocalDate.of((value / 10000).toInt(), (value / 100 % 100).toInt(), (value % 100).toInt())
        return date.atStartOfDay().toInstant(ZoneOffset.UTC).toEpochMilli()
    }
}

package dev.xrack.sdk.consumer

import android.app.Activity
import android.os.Bundle
import dev.xrack.platform.XRackCalendar
import dev.xrack.platform.XRackCalendarEvent
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackValue
import java.io.File
import java.time.Instant
import java.time.LocalDate

class CalendarEditorActivity : Activity() {
    private lateinit var view: XRackSurfaceView

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val module = File(cacheDir, "calendar-editor.mlir")
        assets.open(module.name).use { source -> module.outputStream().use { source.copyTo(it) } }
        view = XRackSurfaceView(this)
        view.open(module, "CalendarSample")
        view.on("edit-event") { arguments ->
            val allDay = (arguments.singleOrNull() as? XRackValue.Bool)?.value ?: return@on null
            val status = try {
                if (XRackCalendar.editEvent(this@CalendarEditorActivity, draft(allDay))) {
                    "Calendar editor opened"
                } else {
                    "No compatible calendar app"
                }
            } catch (error: RuntimeException) {
                error.message ?: "Android could not open the calendar editor."
            }
            view.setValue("status", XRackValue.String(status))
            null
        }
        setContentView(view)
    }

    override fun onDestroy() {
        view.close()
        super.onDestroy()
    }

    private fun draft(allDay: Boolean): XRackCalendarEvent = if (allDay) {
        val day = LocalDate.of(2030, 6, 15)
        XRackCalendarEvent.allDay("XRack field day", day, day.plusDays(1), "Studio 2", "Bring project notes.")
    } else {
        XRackCalendarEvent.timed(
            "XRack workshop", Instant.ofEpochMilli(1_907_755_200_000), Instant.ofEpochMilli(1_907_759_700_000),
            "Studio 2", "Bring project notes.",
        )
    }
}

package dev.xrack.platform

import android.app.Activity
import android.app.AlertDialog
import android.app.DatePickerDialog
import android.app.Dialog
import android.content.DialogInterface
import android.content.res.Configuration
import android.text.format.DateFormat
import android.view.ContextThemeWrapper
import android.widget.TimePicker
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneId
import java.util.Locale
import kotlin.coroutines.resume
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext

/** Presents Android's date and time controls and returns civil calendar values. */
object XRackDateTimePicker {
    suspend fun pickDate(
        activity: Activity, initial: LocalDate,
        minimum: LocalDate = LocalDate.of(1, 1, 1), maximum: LocalDate = LocalDate.of(9999, 12, 31),
    ): LocalDate? = pick(activity, DATE, dateCode(initial), dateCode(minimum), dateCode(maximum))?.let(::date)

    /** The user chooses hours and minutes. The initial seconds are retained. */
    suspend fun pickTime(
        activity: Activity, initial: LocalTime, minimum: LocalTime = LocalTime.MIN,
        maximum: LocalTime = LocalTime.of(23, 59, 59),
    ): LocalTime? {
        require(listOf(initial, minimum, maximum).all { it.nano == 0 }) { "Use whole seconds for the time picker." }
        return pick(activity, TIME, initial.toSecondOfDay(), minimum.toSecondOfDay(), maximum.toSecondOfDay())
            ?.let { LocalTime.ofSecondOfDay(it.toLong()) }
    }

    internal suspend fun pick(activity: Activity, mode: Int, initial: Int, min: Int, max: Int): Int? {
        require(initial in min..max) { "The initial value must be within the picker range." }
        return when (mode) {
            DATE -> present(activity) { reply -> dateDialog(activity, initial, min, max, reply) }
            TIME -> present(activity) { reply -> timeDialog(activity, initial, min, max, reply) }
            else -> error("Unknown date and time picker mode.")
        }
    }

    private suspend fun present(activity: Activity, create: ((Int) -> Unit) -> Dialog): Int? =
        withContext(Dispatchers.Main.immediate) {
            check(!activity.isFinishing && !activity.isDestroyed && activity.hasWindowFocus()) {
                "The date and time picker requires the focused Android Activity."
            }
            var selected: Int? = null
            val dialog = create { selected = it }
            val lifecycle = XRackApplicationLifecycle(activity)
            lifecycle.onBackground = dialog::dismiss
            try {
                suspendCancellableCoroutine { reply ->
                    dialog.setOnDismissListener {
                        if (reply.isActive) reply.resume(selected)
                    }
                    dialog.show()
                }
            } finally {
                dialog.dismiss()
                lifecycle.close()
            }
        }

    private fun dateDialog(activity: Activity, initial: Int, min: Int, max: Int, reply: (Int) -> Unit): Dialog {
        val start = date(initial)
        val minimum = localMillis(date(min))
        val maximum = localMillis(date(max))
        localMillis(start)
        val locale = Locale.Builder()
            .setLocale(activity.resources.configuration.locales[0])
            .setUnicodeLocaleKeyword("ca", "gregory")
            .build()
        val context = ContextThemeWrapper(activity, 0).apply {
            applyOverrideConfiguration(Configuration(activity.resources.configuration).apply { setLocale(locale) })
        }
        val dialog = DatePickerDialog(context, { _, year, month, day ->
            val result = dateCode(LocalDate.of(year, month + 1, day))
            if (result in min..max) reply(result)
        }, start.year, start.monthValue - 1, start.dayOfMonth)
        val picker = dialog.datePicker
        if (minimum > picker.maxDate) picker.maxDate = maximum
        picker.minDate = minimum
        picker.maxDate = maximum
        picker.updateDate(start.year, start.monthValue - 1, start.dayOfMonth)
        return dialog
    }

    private fun timeDialog(activity: Activity, initial: Int, min: Int, max: Int, reply: (Int) -> Unit): Dialog {
        require(initial in 0..86399 && min in 0..86399 && max in 0..86399) { "Provide a valid time of day." }
        val seconds = initial % 60
        val picker = TimePicker(activity).apply {
            setIs24HourView(DateFormat.is24HourFormat(activity))
            hour = initial / 3600
            minute = initial / 60 % 60
        }
        fun current() = picker.hour * 3600 + picker.minute * 60 + seconds
        val dialog = AlertDialog.Builder(activity)
            .setView(picker)
            .setNegativeButton(android.R.string.cancel, null)
            .setPositiveButton(android.R.string.ok, null)
            .create()
        dialog.setOnShowListener {
            val accept = dialog.getButton(DialogInterface.BUTTON_POSITIVE)
            picker.setOnTimeChangedListener { _, _, _ -> accept.isEnabled = current() in min..max }
            accept.setOnClickListener {
                picker.clearFocus()
                val value = current()
                if (value in min..max) {
                    reply(value)
                    dialog.dismiss()
                }
            }
        }
        return dialog
    }

    private fun localMillis(date: LocalDate): Long {
        val local = date.atStartOfDay(ZoneId.systemDefault())
        require(local.toLocalDate() == date) { "The system calendar cannot represent this date." }
        return local.toInstant().toEpochMilli()
    }

    private fun date(value: Int): LocalDate = LocalDate.of(value / 10000, value / 100 % 100, value % 100)
        .also { require(it.year in 1..9999) { "The date year must be between 1 and 9999." } }

    private fun dateCode(date: LocalDate): Int {
        require(date.year in 1..9999) { "The date year must be between 1 and 9999." }
        return date.year * 10000 + date.monthValue * 100 + date.dayOfMonth
    }

    private const val DATE = 0
    private const val TIME = 1
}

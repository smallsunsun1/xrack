package dev.xrack.platform

import android.os.Build
import android.view.HapticFeedbackConstants as Effect
import android.view.View

/** System touch feedback associated with a user interaction. */
enum class XRackHapticFeedback(internal val code: Int) {
    Selection(0),
    LightImpact(1),
    MediumImpact(2),
    HeavyImpact(3),
    Success(4),
    Warning(5),
    Error(6),
}

internal object XRackHaptics {
    fun perform(view: View, feedback: XRackHapticFeedback): Boolean {
        if (!view.isAttachedToWindow || !view.isShown || !view.hasWindowFocus()) return false
        val effect = when (feedback) {
            XRackHapticFeedback.Selection -> if (Build.VERSION.SDK_INT >= 34) Effect.SEGMENT_TICK else Effect.CLOCK_TICK
            XRackHapticFeedback.LightImpact -> Effect.KEYBOARD_TAP
            XRackHapticFeedback.MediumImpact -> Effect.CONTEXT_CLICK
            XRackHapticFeedback.HeavyImpact, XRackHapticFeedback.Warning -> Effect.LONG_PRESS
            XRackHapticFeedback.Success -> if (Build.VERSION.SDK_INT >= 30) Effect.CONFIRM else Effect.VIRTUAL_KEY
            XRackHapticFeedback.Error -> if (Build.VERSION.SDK_INT >= 30) Effect.REJECT else Effect.LONG_PRESS
        }
        return view.performHapticFeedback(effect)
    }
}

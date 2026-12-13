package dev.xrack.platform

import android.app.Activity
import android.content.pm.ActivityInfo
import android.os.Looper

/** The preferred orientation for the current page of a mobile Activity. */
enum class XRackScreenOrientation {
    SYSTEM, PORTRAIT, LANDSCAPE,
}

/** Apply orientation policy to the host Activity, shared by all views in its window. */
class XRackScreenOrientationController(private val activity: Activity) {
    private var previous: Int? = null

    /** Call on the main thread. SYSTEM restores the policy in effect before the first override. */
    fun set(orientation: XRackScreenOrientation) {
        check(Looper.myLooper() == Looper.getMainLooper()) { "Set screen orientation on the UI thread." }
        if (orientation == XRackScreenOrientation.SYSTEM) {
            val restored = previous ?: return
            previous = null
            activity.requestedOrientation = restored
            return
        }
        val current = activity.requestedOrientation
        if (previous == null) previous = current
        val requested = when (orientation) {
            XRackScreenOrientation.PORTRAIT -> ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT
            XRackScreenOrientation.LANDSCAPE -> ActivityInfo.SCREEN_ORIENTATION_USER_LANDSCAPE
            XRackScreenOrientation.SYSTEM -> current
        }
        if (requested != current) activity.requestedOrientation = requested
    }
}

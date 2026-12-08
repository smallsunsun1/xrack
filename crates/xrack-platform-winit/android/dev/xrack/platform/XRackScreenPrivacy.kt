package dev.xrack.platform

import android.os.Looper
import android.view.Window
import android.view.WindowManager
import java.util.WeakHashMap

/** Applies Android's secure-window policy while at least one request is active. */
object XRackScreenPrivacy {
    private class State(val wasSecure: Boolean, var requests: Int = 0)

    private val windows = WeakHashMap<Window, State>()
    private const val SECURE = WindowManager.LayoutParams.FLAG_SECURE

    /** Keep the returned request until the protected content has been removed. */
    @JvmStatic
    fun protect(window: Window): XRackScreenPrivacyRequest {
        checkMainThread()
        val state = windows.getOrPut(window) { State(window.attributes.flags and SECURE != 0) }
        state.requests++
        window.addFlags(SECURE)
        return XRackScreenPrivacyRequest {
            state.requests--
            if (state.requests == 0) {
                windows.remove(window)
                if (!state.wasSecure) window.clearFlags(SECURE)
            }
        }
    }

    internal fun checkMainThread() {
        check(Looper.myLooper() === Looper.getMainLooper()) { "Manage window privacy on the Android main thread." }
    }
}

/** A request to protect an Android window. Release it on the main thread. */
class XRackScreenPrivacyRequest internal constructor(private var release: (() -> Unit)?) : AutoCloseable {
    override fun close() {
        XRackScreenPrivacy.checkMainThread()
        val callback = release
        release = null
        callback?.invoke()
    }
}

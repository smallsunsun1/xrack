package dev.xrack.platform

import android.os.Looper

/** A request to keep the screen awake while its XRack view is shown. Close on the main thread. */
class XRackScreenAwakeRequest internal constructor(private var release: (() -> Unit)?) : AutoCloseable {
    override fun close() {
        check(Looper.myLooper() === Looper.getMainLooper()) {
            "Release a screen awake request on the Android main thread."
        }
        val callback = release
        release = null
        callback?.invoke()
    }
}

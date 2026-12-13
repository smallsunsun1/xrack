package dev.xrack.platform

import android.view.ViewGroup
import android.widget.FrameLayout
import java.io.File

/** A handle for a named XRack region that offers a private copy to Android drag targets. */
class XRackFileDragSource internal constructor(
    private val owner: XRackSurfaceView,
    internal val anchor: String,
    files: List<File>,
    maxTotalBytes: Long,
) : AutoCloseable {
    private val overlay = XRackFileDragView(owner.context, files.map(File::getPath).toTypedArray(), maxTotalBytes)
    private var closed = false

    /** Preparation runs on a worker. The region can initiate a drag after this becomes true. */
    val isReady: Boolean get() = !closed && overlay.isReady
    val preparationError: String? get() = overlay.preparationError

    /** Wait for the provider copies to be ready. */
    suspend fun awaitReady() { overlay.ready.await() }

    internal fun synchronize(bounds: IntArray?) {
        if (closed) return
        val host = owner.parent as? FrameLayout
        if (host == null || bounds == null) {
            suspendDrag()
            return
        }
        if (overlay.parent !== host) {
            (overlay.parent as? ViewGroup)?.removeView(overlay)
            host.addView(overlay, FrameLayout.LayoutParams(1, 1))
        }
        overlay.place(bounds[0] + owner.left, bounds[1] + owner.top, bounds[2], bounds[3], true)
    }

    internal fun suspendDrag() { overlay.place(0, 0, 0, 0, false) }

    override fun close() {
        owner.checkUiThread()
        if (closed) return
        closed = true
        owner.removeFileDrag(this)
        overlay.dispose()
    }
}

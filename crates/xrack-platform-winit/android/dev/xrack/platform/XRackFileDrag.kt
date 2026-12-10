package dev.xrack.platform

import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.widget.FrameLayout
import android.widget.TextView
import java.io.File
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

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

internal class XRackFileDragView(
    context: Context,
    paths: Array<String>,
    maxTotalBytes: Long,
    onPrepared: (String?) -> Unit = {},
) : View(context) {
    private val scope = CoroutineScope(Dispatchers.Main.immediate)
    private var payload: Intent? = null
    private var offered = false
    private var visible = false
    private var bounds: List<Int>? = null
    private var disposed = false
    val ready = CompletableDeferred<Unit>()
    var preparationError: String? = null
        private set
    val isReady: Boolean get() = payload != null

    init {
        visibility = GONE
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        setOnLongClickListener { startFileDrag() }
        scope.launch {
            val context = context.applicationContext
            var prepared: Intent? = null
            try {
                val next = withContext(Dispatchers.IO) {
                    XRackShareProvider.prepare(context, paths, maxTotalBytes).also {
                        prepared = it
                        XRackShareProvider.holdForDrag(context, it)
                    }
                }
                payload = next
                prepared = null
                updateVisibility()
                ready.complete(Unit)
                onPrepared(null)
            } catch (canceled: CancellationException) {
                throw canceled
            } catch (failure: Exception) {
                preparationError = failure.message ?: "Could not prepare the dragged files."
                ready.completeExceptionally(failure)
                onPrepared(preparationError)
            } finally {
                prepared?.let { intent ->
                    withContext(Dispatchers.IO + NonCancellable) { XRackShareProvider.releaseDrag(context, intent, false) }
                }
            }
        }
    }

    fun startFileDrag(): Boolean {
        val data = payload?.clipData ?: return false
        if (!isShown || disposed) return false
        val preview = dragPreview(data.getItemAt(0).uri?.lastPathSegment.orEmpty(), data.itemCount)
        return startDragAndDrop(data, DragShadowBuilder(preview), null, DRAG_FLAG_GLOBAL or DRAG_FLAG_GLOBAL_URI_READ)
            .also { if (it) offered = true }
    }

    private fun dragPreview(name: String, files: Int): TextView {
        val caption = if (files == 1) name else "$name (+${files - 1})"
        return TextView(context).apply {
            text = caption.take(80)
            setTextColor(Color.WHITE)
            val padding = (resources.displayMetrics.density * 10).toInt()
            setPadding(padding, padding / 2, padding, padding / 2)
            background = GradientDrawable().apply {
                setColor(Color.rgb(47, 66, 91))
                cornerRadius = padding.toFloat()
            }
            measure(MeasureSpec.UNSPECIFIED, MeasureSpec.UNSPECIFIED)
            layout(0, 0, measuredWidth, measuredHeight)
        }
    }

    fun place(x: Int, y: Int, width: Int, height: Int, visible: Boolean) {
        val next = listOf(x, y, width, height)
        if (visible && bounds != next) {
            bounds = next
            layoutParams = FrameLayout.LayoutParams(width, height, Gravity.TOP or Gravity.LEFT).apply {
                leftMargin = x
                topMargin = y
            }
        }
        this.visible = visible
        updateVisibility()
    }

    private fun updateVisibility() { visibility = if (visible && isReady && !disposed) VISIBLE else GONE }

    fun dispose() {
        if (disposed) return
        disposed = true
        ready.cancel()
        scope.cancel()
        (parent as? ViewGroup)?.removeView(this)
        // Once offered, Android may still have a recipient reading a granted URI.
        payload?.let { intent ->
            val context = context.applicationContext
            val keep = offered
            CoroutineScope(Dispatchers.IO).launch { XRackShareProvider.releaseDrag(context, intent, keep) }
        }
        payload = null
    }
}

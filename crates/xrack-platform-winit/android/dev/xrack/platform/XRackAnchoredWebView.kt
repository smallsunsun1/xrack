package dev.xrack.platform

import android.os.Looper
import android.view.View
import android.widget.FrameLayout
import java.lang.ref.WeakReference
import kotlin.math.roundToInt

/** A native webpage over one named rectangle in an XRackSurfaceView. Use on the main thread. */
class XRackAnchoredWebView internal constructor(
    view: XRackSurfaceView,
    internal val anchor: String,
    initialUrl: String,
    private val origin: String?,
) : AutoCloseable {
    private val owner = WeakReference(view)
    private val messages = ArrayDeque<String>()
    private var child: XRackWebView? = null
    private var url = initialUrl
    private var closed = false

    var lastError: RuntimeException? = null
        private set

    val isVisible: Boolean get() = child?.isShown == true

    fun navigate(url: String) {
        val view = requireOwner()
        view.webOrigin(url)
        child?.loadUrl(url)
        this.url = url
        lastError = null
        view.scheduleWebFrame()
    }

    /** Dispatch a message to a page still at the origin of the initial URL. */
    fun postMessage(text: String) {
        val view = requireOwner()
        val target = checkNotNull(origin) { "WebView messages are disabled." }
        val browser = checkNotNull(child) { "WebView is waiting for a visible anchor." }
        browser.evaluateJavascript(view.webMessageScript(target, text), null)
    }

    fun takeMessage(): String? {
        requireOwner()
        return messages.removeFirstOrNull()
    }

    internal fun synchronize(bounds: IntArray?) {
        if (closed || lastError != null) return
        val view = owner.get() ?: return
        if (bounds == null) {
            child?.visibility = View.GONE
            return
        }
        val parent = view.parent as? FrameLayout ?: return
        try {
            val browser = child ?: XRackWebView(view.context, origin.orEmpty(), ::receive).also {
                child = it
                parent.addView(it, FrameLayout.LayoutParams(1, 1))
                it.loadUrl(url)
            }
            browser.place(
                view.x.roundToInt() - parent.paddingLeft + bounds[0],
                view.y.roundToInt() - parent.paddingTop + bounds[1],
                bounds[2], bounds[3], true,
            )
        } catch (error: RuntimeException) {
            suspend()
            lastError = error
        }
    }

    internal fun suspend() {
        child?.dispose()
        child = null
        messages.clear()
    }

    override fun close() {
        check(Looper.myLooper() == Looper.getMainLooper()) { "XRack WebView requires the main thread." }
        val view = owner.get()
        if (closed) return
        closed = true
        view?.removeWebView(this)
        suspend()
    }

    private fun receive(text: String) {
        if (!closed && messages.size < 32 && text.encodeToByteArray().size <= 64 * 1024) {
            messages.addLast(text)
        }
    }

    private fun requireOwner(): XRackSurfaceView {
        val view = checkNotNull(owner.get()) { "The XRack view has been released." }
        view.checkUiThread()
        check(!closed) { "The XRack WebView is closed." }
        return view
    }
}

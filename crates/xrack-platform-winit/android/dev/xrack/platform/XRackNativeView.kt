package dev.xrack.platform

import android.os.Looper
import android.view.Gravity
import android.view.View
import android.widget.FrameLayout
import java.lang.ref.WeakReference
import kotlin.math.roundToInt

/** One fresh Android view per mount. Use visibility to pause device work. */
class XRackNativeContent(
    val view: View,
    val onVisibility: (Boolean) -> Unit = {},
    val onClose: () -> Unit = {},
)

/** Host-owned provider table. Registration never instantiates a view. */
class XRackNativeViews {
    private val providers = mutableMapOf<String, (XRackSurfaceView) -> XRackNativeContent>()

    fun register(name: String, create: (XRackSurfaceView) -> XRackNativeContent) {
        check(Looper.myLooper() == Looper.getMainLooper())
        require(name.isNotBlank() && name !in providers) { "Expected a unique native view provider." }
        providers[name] = create
    }

    fun mount(host: XRackSurfaceView, anchor: String, provider: String): XRackNativeView {
        host.checkUiThread()
        val create = requireNotNull(providers[provider]) { "Unknown native view provider: $provider" }
        return host.attachNativeView(anchor, create)
    }
}

/** An interactive overlay. Close it on the main thread to release the provider. */
class XRackNativeView internal constructor(
    owner: XRackSurfaceView,
    internal val anchor: String,
    content: XRackNativeContent,
) : AutoCloseable {
    private val owner = WeakReference(owner)
    // A closed handle must not retain its Activity through a detached parent.
    private var viewport: FrameLayout? = FrameLayout(owner.context).apply {
        clipChildren = true
        visibility = View.GONE
        importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
    }
    internal val region = IntArray(8)
    private var content: XRackNativeContent? = content
    private var active = false
    val isVisible: Boolean get() = active
    val isClosed: Boolean get() = content == null

    init {
        require(content.view !== owner && content.view.parent == null) { "Return a fresh, unparented native view." }
        checkNotNull(viewport).addView(content.view, FrameLayout.LayoutParams(1, 1, Gravity.LEFT or Gravity.TOP))
    }

    internal fun synchronize() {
        val entry = content ?: return
        val viewport = viewport ?: return
        val host = owner.get() ?: return
        val parent = host.parent as? FrameLayout
        if (parent == null || !host.isShown || !host.hasWindowFocus()) {
            suspend()
            return
        }
        if (viewport.parent == null) parent.addView(viewport, FrameLayout.LayoutParams(1, 1, Gravity.LEFT or Gravity.TOP))
        place(viewport, host.x.roundToInt() - parent.paddingLeft + region[4],
            host.y.roundToInt() - parent.paddingTop + region[5], region[6], region[7])
        place(entry.view, region[0] - region[4], region[1] - region[5], region[2], region[3])
        if (!active) {
            active = true
            viewport.visibility = View.VISIBLE
            entry.onVisibility(true)
        }
    }

    private fun place(child: View, left: Int, top: Int, width: Int, height: Int) {
        val params = child.layoutParams as FrameLayout.LayoutParams
        if (params.leftMargin != left || params.topMargin != top ||
            params.width != width || params.height != height) {
            params.leftMargin = left
            params.topMargin = top
            params.width = width
            params.height = height
            child.layoutParams = params
        }
    }

    internal fun suspend() {
        val entry = content ?: return
        if (!active) return
        active = false
        entry.view.clearFocus()
        viewport?.visibility = View.GONE
        entry.onVisibility(false)
    }

    internal fun detach() {
        suspend()
        val viewport = viewport ?: return
        (viewport.parent as? FrameLayout)?.removeView(viewport)
    }

    override fun close() {
        check(Looper.myLooper() == Looper.getMainLooper())
        val entry = content ?: return
        content = null
        val viewport = checkNotNull(viewport)
        this.viewport = null
        owner.get()?.removeNativeView(this)
        val wasActive = active
        active = false
        entry.view.clearFocus()
        (viewport.parent as? FrameLayout)?.removeView(viewport)
        viewport.removeView(entry.view)
        try {
            if (wasActive) entry.onVisibility(false)
        } finally {
            entry.onClose()
        }
    }
}

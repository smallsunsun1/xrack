package dev.xrack.platform.compose

import android.content.Context
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import dev.xrack.platform.XRackSurfaceView

data class XRackContentOptions(
    /** Measure wrap-content axes from the XRack component. */
    val sizeToContent: Boolean = false,
    /** Let a parent such as LazyColumn handle passive drags and scroll remaining distance. */
    val allowParentScrollInterception: Boolean = false,
)

/**
 * Embeds an XRack component in Compose. Open or load the component in [onMount].
 * Keep [identity] stable across recompositions to preserve instance state.
 * Return a cleanup action from [onMount] for resources owned by that instance.
 */
@Composable
fun XRackContent(
    identity: Any,
    modifier: Modifier = Modifier,
    onMount: (XRackSurfaceView) -> (() -> Unit)?,
    onUpdate: (XRackSurfaceView) -> Unit = {},
) = XRackContent(identity, modifier, XRackContentOptions(), onMount, onUpdate)

@Composable
fun XRackContent(
    identity: Any,
    modifier: Modifier = Modifier,
    options: XRackContentOptions,
    onMount: (XRackSurfaceView) -> (() -> Unit)?,
    onUpdate: (XRackSurfaceView) -> Unit = {},
) {
    key(identity) {
        AndroidView(
            factory = { context ->
                XRackComposeHost(context).also {
                    it.configure(options)
                    it.mount(onMount)
                }
            },
            modifier = modifier,
            onReset = null,
            onRelease = XRackComposeHost::release,
            update = {
                it.configure(options)
                onUpdate(it.surface)
            },
        )
    }
}

private class XRackComposeHost(context: Context) : FrameLayout(context) {
    val surface = XRackSurfaceView(context)
    private var cleanup: (() -> Unit)? = null
    private var options: XRackContentOptions? = null

    init {
        addView(surface, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
    }

    fun configure(options: XRackContentOptions) {
        if (this.options == options) return
        val extent = if (options.sizeToContent) LayoutParams.WRAP_CONTENT else LayoutParams.MATCH_PARENT
        val hostLayout = layoutParams ?: ViewGroup.LayoutParams(extent, extent)
        if (layoutParams == null || hostLayout.width != extent || hostLayout.height != extent) {
            hostLayout.width = extent
            hostLayout.height = extent
            layoutParams = hostLayout
            surface.layoutParams = LayoutParams(extent, extent)
        }
        surface.sizeToContent = options.sizeToContent
        surface.allowParentScrollInterception = options.allowParentScrollInterception
        isNestedScrollingEnabled = options.allowParentScrollInterception
        this.options = options
    }

    fun mount(onMount: (XRackSurfaceView) -> (() -> Unit)?) {
        try {
            cleanup = onMount(surface)
        } catch (error: Throwable) {
            surface.close()
            throw error
        }
    }

    fun release() {
        val dispose = cleanup
        cleanup = null
        try {
            dispose?.invoke()
        } finally {
            surface.close()
        }
    }
}

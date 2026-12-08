package dev.xrack.platform.compose

import android.content.Context
import android.widget.FrameLayout
import androidx.compose.runtime.Composable
import androidx.compose.runtime.key
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import dev.xrack.platform.XRackSurfaceView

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
) {
    key(identity) {
        AndroidView(
            factory = { context -> XRackComposeHost(context).also { it.mount(onMount) } },
            modifier = modifier,
            onReset = null,
            onRelease = XRackComposeHost::release,
            update = { onUpdate(it.surface) },
        )
    }
}

private class XRackComposeHost(context: Context) : FrameLayout(context) {
    val surface = XRackSurfaceView(context)
    private var cleanup: (() -> Unit)? = null

    init {
        addView(surface, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT))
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

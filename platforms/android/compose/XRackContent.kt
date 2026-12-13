package dev.xrack.platform.compose

import android.content.Context
import android.view.ViewGroup
import android.widget.FrameLayout
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.State
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import dev.xrack.platform.XRackSurfaceView
import dev.xrack.platform.XRackMutableProperty
import dev.xrack.platform.XRackProperty

/** Observe a generated read-only property for the lifetime of this composition. */
@Composable
fun <T : Any> rememberXRackState(property: XRackProperty<T>): State<T> {
    val state = remember(property) { mutableStateOf(property.read()) }
    DisposableEffect(property) {
        val connection = property.synchronize { state.value = it }
        onDispose { connection.disconnect() }
    }
    return state
}

/** Bind a native Compose control to a writable property of the mounted component. */
@Composable
fun <T : Any> rememberXRackState(property: XRackMutableProperty<T>): MutableState<T> {
    val state = remember(property) { BoundState(property) }
    DisposableEffect(property) {
        val connection = property.synchronize { state.sample.value = it }
        state.attached = true
        onDispose {
            state.attached = false
            connection.disconnect()
        }
    }
    return state
}

private class BoundState<T : Any>(private val property: XRackMutableProperty<T>) : MutableState<T> {
    val sample = mutableStateOf(property.read())
    var attached = false
    override var value: T
        get() = sample.value
        set(input) {
            check(attached) { "This XRack state has left the composition" }
            sample.value = property.write(input)
        }
    override fun component1(): T = value
    override fun component2(): (T) -> Unit = { value = it }
}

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

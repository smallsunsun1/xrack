package dev.xrack.platform

import android.app.Activity
import android.app.Application
import android.os.Bundle
import android.os.Looper
import android.view.View
import android.view.ViewTreeObserver
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleOwner
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.channels.awaitClose
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.buffer
import kotlinx.coroutines.flow.callbackFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class XRackApplicationState {
    Active,
    Inactive,
    Background,
}

internal fun <T> observeActiveActivity(activity: Activity, read: () -> T): Flow<T> = callbackFlow {
    if (activity.isDestroyed) {
        close()
        return@callbackFlow
    }
    val lifecycle = XRackApplicationLifecycle(activity)
    lifecycle.onActive = { trySend(read()) }
    lifecycle.onClosed = { close() }
    if (lifecycle.state.value == XRackApplicationState.Active) trySend(read())
    awaitClose { lifecycle.close() }
}.buffer(Channel.CONFLATED).flowOn(Dispatchers.Main.immediate).distinctUntilChanged()

/** Observes the lifecycle and window focus of one Activity. Create and close on the main thread. */
class XRackApplicationLifecycle(private val activity: Activity) : AutoCloseable {
    init {
        checkMainThread()
        check(!activity.isDestroyed) { "Cannot observe a destroyed Activity." }
    }

    private val decor = activity.window.decorView
    private var started: Boolean
    private var resumed: Boolean

    init {
        val initial = (activity as? LifecycleOwner)?.lifecycle?.currentState
        started = initial?.isAtLeast(Lifecycle.State.STARTED)
            ?: (decor.isAttachedToWindow && decor.windowVisibility == View.VISIBLE)
        resumed = initial?.isAtLeast(Lifecycle.State.RESUMED) ?: started
    }

    private var focused = activity.hasWindowFocus()
    private var closed = false
    private val work = mutableSetOf<(XRackApplicationState?) -> Unit>()
    internal var onBackground: (() -> Unit)? = null
    internal var onActive: (() -> Unit)? = null
    internal var onStateChanged: ((XRackApplicationState) -> Unit)? = null
    internal var onClosed: (() -> Unit)? = null
    private val current = MutableStateFlow(applicationState())

    /** The current state and subsequent changes for the observed Activity. */
    val state: StateFlow<XRackApplicationState> = current.asStateFlow()

    /**
     * Run [block] on the main dispatcher on each activation. Losing focus
     * cancels the current block. Its cleanup finishes before the next run.
     * Closing this observer or cancelling the caller ends the registration.
     */
    suspend fun repeatWhileActive(block: suspend CoroutineScope.() -> Unit) {
        withContext(Dispatchers.Main.immediate) {
            if (closed) return@withContext
            val activations = Channel<Long>(Channel.CONFLATED)
            var generation = 0L
            var running: Job? = null
            // Cancel on the actual transition. A StateFlow collector alone can
            // miss an inactive/active pair delivered before its next dispatch.
            val changed: (XRackApplicationState?) -> Unit = { next ->
                generation++
                if (next == XRackApplicationState.Active) {
                    activations.trySend(generation)
                } else {
                    running?.cancel()
                    if (next == null) activations.close()
                }
            }
            work.add(changed)
            try {
                changed(state.value)
                for (activation in activations) {
                    running?.join()
                    if (activation != generation || closed) continue
                    val task = launch(start = CoroutineStart.LAZY, block = block)
                    running = task
                    task.start()
                }
            } finally {
                work.remove(changed)
                running?.cancel()
                activations.cancel()
            }
        }
    }

    private val focusListener = ViewTreeObserver.OnWindowFocusChangeListener { hasFocus ->
        focused = hasFocus
        publish()
    }

    private val callbacks = object : Application.ActivityLifecycleCallbacks {
        override fun onActivityCreated(host: Activity, savedInstanceState: Bundle?) = Unit
        override fun onActivitySaveInstanceState(host: Activity, outState: Bundle) = Unit

        override fun onActivityStarted(host: Activity) {
            if (host !== activity) return
            started = true
            publish()
        }

        override fun onActivityResumed(host: Activity) {
            if (host !== activity) return
            started = true
            resumed = true
            focused = activity.hasWindowFocus()
            publish()
        }

        override fun onActivityPaused(host: Activity) {
            if (host !== activity) return
            resumed = false
            publish()
        }

        override fun onActivityStopped(host: Activity) {
            if (host !== activity) return
            started = false
            resumed = false
            publish()
        }

        override fun onActivityDestroyed(host: Activity) {
            if (host !== activity) return
            started = false
            resumed = false
            publish()
            close()
        }
    }

    init {
        decor.viewTreeObserver.addOnWindowFocusChangeListener(focusListener)
        activity.application.registerActivityLifecycleCallbacks(callbacks)
    }

    private fun applicationState(): XRackApplicationState = when {
        !started -> XRackApplicationState.Background
        resumed && focused -> XRackApplicationState.Active
        else -> XRackApplicationState.Inactive
    }

    private fun publish() {
        if (closed) return
        val next = applicationState()
        if (current.value == next) return
        val observers = work.toList()
        current.value = next
        observers.forEach { if (it in work) it(next) }
        onStateChanged?.invoke(next)
        if (next == XRackApplicationState.Background) onBackground?.invoke()
        if (next == XRackApplicationState.Active) onActive?.invoke()
    }

    /** Stops observation. Cancel any coroutine collecting [state] when its work ends. */
    override fun close() {
        checkMainThread()
        if (closed) return
        closed = true
        work.toList().forEach { it(null) }
        work.clear()
        onBackground = null
        onActive = null
        onStateChanged = null
        activity.application.unregisterActivityLifecycleCallbacks(callbacks)
        val observer = decor.viewTreeObserver
        if (observer.isAlive) observer.removeOnWindowFocusChangeListener(focusListener)
        val notify = onClosed
        onClosed = null
        notify?.invoke()
    }

    private fun checkMainThread() {
        check(Looper.myLooper() === Looper.getMainLooper()) {
            "Observe the Activity lifecycle on the Android main thread."
        }
    }
}

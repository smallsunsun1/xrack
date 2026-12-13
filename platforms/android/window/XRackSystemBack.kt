package dev.xrack.platform

import android.animation.ValueAnimator
import android.annotation.TargetApi
import android.app.Activity
import android.os.Build
import android.view.ViewTreeObserver
import android.view.WindowInsets
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher

/** Owns a window's callback only while XRack has a Back target. */
@TargetApi(33)
internal class XRackSystemBack(
    activity: Activity,
    private val dispatch: (Int, Float) -> Unit,
) : AutoCloseable {
    private val dispatcher = activity.onBackInvokedDispatcher
    private val decor = activity.window.decorView
    private val callback = if (Build.VERSION.SDK_INT >= 34) Animation() else OnBackInvokedCallback { invoke() }
    private var registered = false
    private var mode = 0
    private var active = false
    private var direction = 0
    private val layoutListener = ViewTreeObserver.OnGlobalLayoutListener { reconcile() }

    init {
        decor.viewTreeObserver.addOnGlobalLayoutListener(layoutListener)
    }

    private fun keyboardVisible() =
        decor.rootWindowInsets?.isVisible(WindowInsets.Type.ime()) == true

    fun update(next: Int) {
        mode = next
        if (mode != 2 && direction != 0) {
            direction = 0
            dispatch(PROGRESS, 0f)
        }
        reconcile()
    }

    private fun reconcile() {
        // Let the IME receive Back first. Registering our stack callback after
        // the input connection would let a single Back discard the form.
        val required = active || (mode != 0 && !keyboardVisible())
        if (required == registered) return
        registered = required
        if (required) dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
        else dispatcher.unregisterOnBackInvokedCallback(callback)
    }

    private fun start(edge: Int) {
        if (!registered) return
        if (active) cancel()
        active = true
        direction = if (mode == 2 && ValueAnimator.areAnimatorsEnabled()) edge else 0
        dispatch(STARTED, 0f)
    }

    private fun cancel() {
        if (!active) return
        active = false
        direction = 0
        dispatch(CANCELLED, 0f)
        reconcile()
    }

    private fun invoke() {
        if (!registered) return
        if (keyboardVisible()) {
            cancel()
            hideXrackKeyboard(decor)
            return
        }
        val gesture = active
        active = false
        direction = 0
        dispatch(if (gesture) COMMITTED else PRESSED, 0f)
        reconcile()
    }

    fun suspendBack() {
        mode = 0
        cancel()
        reconcile()
    }

    override fun close() {
        val observer = decor.viewTreeObserver
        if (observer.isAlive) observer.removeOnGlobalLayoutListener(layoutListener)
        suspendBack()
    }

    @TargetApi(34)
    private inner class Animation : OnBackAnimationCallback {
        override fun onBackStarted(event: BackEvent) = start(if (event.swipeEdge == BackEvent.EDGE_RIGHT) -1 else 1)
        override fun onBackProgressed(event: BackEvent) {
            if (active && direction != 0 && event.progress.isFinite()) {
                dispatch(PROGRESS, direction * event.progress.coerceIn(0f, 1f))
            }
        }
        override fun onBackCancelled() = cancel()
        override fun onBackInvoked() = invoke()
    }

    companion object {
        const val STARTED = 0
        const val CANCELLED = 1
        const val COMMITTED = 2
        const val PRESSED = 3
        const val PROGRESS = 4
    }
}

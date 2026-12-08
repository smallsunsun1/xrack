package dev.xrack.platform

import android.animation.ValueAnimator
import android.annotation.TargetApi
import android.app.Activity
import android.os.Build
import android.view.View
import android.window.BackEvent
import android.window.OnBackAnimationCallback
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher

/** Owns a window's callback only while XRack has a Back target. */
@TargetApi(33)
internal class XRackSystemBack(
    activity: Activity,
    private val content: () -> View?,
    private val dispatch: (Int) -> Unit,
) : AutoCloseable {
    private val dispatcher = activity.onBackInvokedDispatcher
    private val callback = if (Build.VERSION.SDK_INT >= 34) Animation() else OnBackInvokedCallback { invoke() }
    private var registered = false
    private var mode = 0
    private var active = false
    private var motion: Motion? = null

    fun update(next: Int) {
        mode = next
        if (mode != 2) clearMotion()
        reconcile()
    }

    private fun reconcile() {
        val required = active || mode != 0
        if (required == registered) return
        registered = required
        if (required) dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, callback)
        else dispatcher.unregisterOnBackInvokedCallback(callback)
    }

    private fun start(edge: Int) {
        if (!registered) return
        if (active) cancel()
        active = true
        if (mode == 2 && ValueAnimator.areAnimatorsEnabled()) {
            motion = content()?.let { Motion(it, edge) }
        }
        dispatch(STARTED)
    }

    private fun cancel() {
        if (!active) return
        active = false
        clearMotion()
        dispatch(CANCELLED)
        reconcile()
    }

    private fun invoke() {
        if (!registered) return
        val gesture = active
        active = false
        clearMotion()
        dispatch(if (gesture) COMMITTED else PRESSED)
        reconcile()
    }

    private fun clearMotion() {
        motion?.reset()
        motion = null
    }

    fun suspendBack() {
        mode = 0
        cancel()
        reconcile()
    }

    override fun close() = suspendBack()

    @TargetApi(34)
    private inner class Animation : OnBackAnimationCallback {
        override fun onBackStarted(event: BackEvent) = start(if (event.swipeEdge == BackEvent.EDGE_RIGHT) -1 else 1)
        override fun onBackProgressed(event: BackEvent) {
            motion?.apply(event.progress)
        }
        override fun onBackCancelled() = cancel()
        override fun onBackInvoked() = invoke()
    }

    private class Motion(private val view: View, edge: Int) {
        private val translationX = view.translationX
        private val scaleX = view.scaleX
        private val scaleY = view.scaleY
        private val distance = edge * 20f * view.resources.displayMetrics.density

        fun apply(progress: Float) {
            if (!progress.isFinite()) return
            val amount = progress.coerceIn(0f, 1f)
            view.translationX = translationX + distance * amount
            view.scaleX = scaleX * (1f - 0.06f * amount)
            view.scaleY = scaleY * (1f - 0.06f * amount)
        }

        fun reset() {
            view.translationX = translationX
            view.scaleX = scaleX
            view.scaleY = scaleY
        }
    }

    companion object {
        const val STARTED = 0
        const val CANCELLED = 1
        const val COMMITTED = 2
        const val PRESSED = 3
    }
}

package dev.xrack.platform

import android.graphics.Rect
import android.graphics.RectF
import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsAnimation
import android.view.WindowManager

internal class XRackImeInsets(private val view: View, private val changed: () -> Unit) {
    private var animated: WindowInsets? = null

    fun current(fallback: WindowInsets? = view.rootWindowInsets): WindowInsets? = animated ?: fallback

    fun attach() {
        if (Build.VERSION.SDK_INT < 30) return
        view.setWindowInsetsAnimationCallback(object : WindowInsetsAnimation.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
            private val animations = mutableSetOf<WindowInsetsAnimation>()

            override fun onPrepare(animation: WindowInsetsAnimation) {
                if (animation.typeMask and WindowInsets.Type.ime() == 0) return
                // onApplyWindowInsets delivers the destination before onProgress delivers the first frame.
                if (animations.isEmpty()) animated = view.rootWindowInsets
                animations.add(animation)
            }

            override fun onProgress(insets: WindowInsets, runningAnimations: MutableList<WindowInsetsAnimation>): WindowInsets {
                val ime = runningAnimations.filter { it.typeMask and WindowInsets.Type.ime() != 0 }
                if (ime.isNotEmpty()) {
                    animations.addAll(ime)
                    animated = insets
                    changed()
                }
                return insets
            }

            override fun onEnd(animation: WindowInsetsAnimation) {
                if (animations.remove(animation) && animations.isEmpty()) {
                    animated = null
                    changed()
                }
            }
        })
    }

    fun detach() {
        if (Build.VERSION.SDK_INT >= 30) view.setWindowInsetsAnimationCallback(null)
        animated = null
    }
}

internal data class XRackWindowGeometry(
    val left: Float = 0f,
    val top: Float = 0f,
    val right: Float = 0f,
    val bottom: Float = 0f,
    val keyboard: RectF? = null,
) {
    companion object {
        fun sample(view: View, insets: WindowInsets? = view.rootWindowInsets): XRackWindowGeometry {
            if (insets == null) return XRackWindowGeometry()
            if (Build.VERSION.SDK_INT >= 30) {
                val metrics = view.context.getSystemService(WindowManager::class.java)?.currentWindowMetrics
                    ?: return XRackWindowGeometry()
                val width = metrics.bounds.width()
                val height = metrics.bounds.height()
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
                val safe = Rect(bars.left, bars.top, width - bars.right, height - bars.bottom)
                val ime = insets.getInsets(WindowInsets.Type.ime())
                val keyboard = if (ime.bottom > 0) {
                    Rect(0, height - ime.bottom, width, height)
                } else null
                return project(view, safe, keyboard, IntArray(2).also(view::getLocationInWindow))
            }
            return legacy(view, insets)
        }

        @Suppress("DEPRECATION")
        private fun legacy(view: View, insets: WindowInsets): XRackWindowGeometry {
            val visible = Rect().also(view::getWindowVisibleDisplayFrame)
            if (visible.isEmpty) return XRackWindowGeometry()
            val origin = IntArray(2).also(view::getLocationOnScreen)
            val bottom = origin[1] + view.height
            val keyboard = if (view.onCheckIsTextEditor() && bottom - visible.bottom > insets.stableInsetBottom) {
                Rect(visible.left, visible.bottom, visible.right, bottom)
            } else null
            val safe = if (keyboard != null) Rect(visible.left, visible.top, visible.right, bottom) else visible
            return project(view, safe, keyboard, origin)
        }

        private fun project(view: View, safe: Rect, keyboard: Rect?, origin: IntArray): XRackWindowGeometry {
            val (x, y) = origin
            val density = view.resources.displayMetrics.density
            return XRackWindowGeometry(
                (safe.left - x).coerceAtLeast(0) / density,
                (safe.top - y).coerceAtLeast(0) / density,
                (x + view.width - safe.right).coerceAtLeast(0) / density,
                (y + view.height - safe.bottom).coerceAtLeast(0) / density,
                keyboard?.let { rect ->
                    RectF((rect.left - x) / density, (rect.top - y) / density,
                        (rect.right - x) / density, (rect.bottom - y) / density)
                },
            )
        }
    }
}

package dev.xrack.platform

import android.content.res.Configuration
import android.os.Build
import android.view.View
import android.view.Window
import android.view.WindowInsets
import android.view.WindowInsetsController

enum class XRackSystemBarContent {
    System,
    Light,
    Dark,
}

/** The owning Activity can apply these preferences to its Window on the main thread. */
data class XRackSystemBars(
    val statusBarVisible: Boolean = true,
    val navigationBarVisible: Boolean = true,
    val content: XRackSystemBarContent = XRackSystemBarContent.System,
) {
    fun applyTo(window: Window) {
        val dark = when (content) {
            XRackSystemBarContent.Dark -> true
            XRackSystemBarContent.Light -> false
            XRackSystemBarContent.System ->
                (window.context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) !=
                    Configuration.UI_MODE_NIGHT_YES
        }
        if (Build.VERSION.SDK_INT >= 30) {
            Modern.apply(window, this, dark)
        } else {
            applyLegacy(window.decorView, dark)
        }
    }

    private object Modern {
        fun apply(window: Window, bars: XRackSystemBars, dark: Boolean) {
            // Obtain the decor first so this also works from Activity.onCreate.
            val decor = window.decorView
            val controller = decor.windowInsetsController
            if (controller == null) {
                decor.post {
                    decor.windowInsetsController?.let { apply(it, bars, dark) }
                }
            } else {
                apply(controller, bars, dark)
            }
        }

        private fun apply(controller: WindowInsetsController, bars: XRackSystemBars, dark: Boolean) {
            val appearance = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS or
                WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            controller.setSystemBarsAppearance(if (dark) appearance else 0, appearance)
            val status = WindowInsets.Type.statusBars()
            val navigation = WindowInsets.Type.navigationBars()
            val shown = (if (bars.statusBarVisible) status else 0) or
                (if (bars.navigationBarVisible) navigation else 0)
            val hidden = (status or navigation) and shown.inv()
            if (shown != 0) controller.show(shown)
            if (hidden != 0) {
                controller.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                controller.hide(hidden)
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun applyLegacy(decor: View, dark: Boolean) {
        val appearance = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR or View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        val visibility = View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
            View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
        var flags = decor.systemUiVisibility and (appearance or visibility).inv()
        if (dark) flags = flags or appearance
        if (!statusBarVisible) flags = flags or View.SYSTEM_UI_FLAG_FULLSCREEN
        if (!navigationBarVisible) flags = flags or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
        if (!statusBarVisible || !navigationBarVisible) flags = flags or View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
        decor.systemUiVisibility = flags
    }
}

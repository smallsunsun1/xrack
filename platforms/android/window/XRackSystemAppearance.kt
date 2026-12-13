package dev.xrack.platform

import android.animation.ValueAnimator
import android.app.LocaleManager
import android.app.UiModeManager
import android.content.Context
import android.content.res.Configuration
import android.database.ContentObserver
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.LocaleList
import android.provider.Settings
import android.text.TextUtils
import android.util.TypedValue
import android.view.View

private fun applicationLocales(context: Context): LocaleList? =
    if (Build.VERSION.SDK_INT >= 33) context.getSystemService(LocaleManager::class.java)?.applicationLocales
    else null

internal fun preferredLocaleTags(context: Context): String {
    val configuration = context.resources.configuration.locales
    return buildList {
        fun collect(locales: LocaleList) {
            for (index in 0 until locales.size()) {
                locales[index]?.stripExtensions()?.toLanguageTag()?.let(::add)
            }
        }
        applicationLocales(context)?.let(::collect)
        collect(configuration)
    }.distinct().joinToString(",")
}

internal data class XRackSystemAppearance(
    val dark: Boolean,
    val rightToLeft: Boolean,
    val textScale: Float,
    val fontScaleSetting: Float,
    val increasedContrast: Boolean,
    val boldText: Boolean,
    val reduceMotion: Boolean,
)

internal class XRackAppearanceObserver(private val view: View, onChange: () -> Unit) {
    private val resolver = view.context.contentResolver
    private val motion = object : ContentObserver(Handler(Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean) = onChange()
    }
    private val durationScale = if (Build.VERSION.SDK_INT >= 33) DurationScaleObserver(onChange) else null
    private val contrast = if (Build.VERSION.SDK_INT >= 34) ContrastObserver(view.context, onChange) else null

    fun attach() {
        if (Build.VERSION.SDK_INT >= 33) durationScale?.attach()
        else resolver.registerContentObserver(Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE), false, motion)
        if (Build.VERSION.SDK_INT >= 34) contrast?.attach()
    }

    fun detach() {
        if (Build.VERSION.SDK_INT >= 33) durationScale?.detach()
        else resolver.unregisterContentObserver(motion)
        if (Build.VERSION.SDK_INT >= 34) contrast?.detach()
    }

    private class DurationScaleObserver(onChange: () -> Unit) {
        private val main = Handler(Looper.getMainLooper())
        private var attached = false
        private val notifyChange = Runnable { if (attached) onChange() }
        // WindowManager can deliver this listener on a Binder thread.
        private val listener = ValueAnimator.DurationScaleChangeListener { main.post(notifyChange) }

        fun attach() {
            attached = true
            ValueAnimator.registerDurationScaleChangeListener(listener)
        }

        fun detach() {
            attached = false
            ValueAnimator.unregisterDurationScaleChangeListener(listener)
            main.removeCallbacks(notifyChange)
        }
    }

    fun sample(): XRackSystemAppearance {
        val resources = view.resources
        val config = resources.configuration
        val metrics = resources.displayMetrics
        // Preserve the linear scale on older devices and for body-size layout heuristics.
        val pixels = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 16f, metrics)
        val unscaled = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, 16f, metrics)
        // Native resources can resolve to a fallback translation while XRack uses the selected app language.
        val direction = applicationLocales(view.context)?.get(0)
            ?.let { TextUtils.getLayoutDirectionFromLocale(it) } ?: config.layoutDirection
        return XRackSystemAppearance(
            dark = config.uiMode and Configuration.UI_MODE_NIGHT_MASK == Configuration.UI_MODE_NIGHT_YES,
            rightToLeft = direction == View.LAYOUT_DIRECTION_RTL,
            textScale = pixels / unscaled,
            fontScaleSetting = config.fontScale,
            increasedContrast = Build.VERSION.SDK_INT >= 34 && contrast?.increased == true,
            boldText = Build.VERSION.SDK_INT >= 31 && config.fontWeightAdjustment in 1..1000,
            reduceMotion = !ValueAnimator.areAnimatorsEnabled(),
        )
    }

    fun sampleFontSizes(): FloatArray? {
        val resources = view.resources
        if (Build.VERSION.SDK_INT < 34 || resources.configuration.fontScale == 1f) return null
        val metrics = resources.displayMetrics
        // Evaluate the public platform conversion in sp, then return logical pixels.
        // Sampling every integer size also covers the fractional sizes used in layout.
        return FloatArray(513) { size ->
            TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, size.toFloat(), metrics) / metrics.density
        }
    }

    private class ContrastObserver(context: Context, onChange: () -> Unit) {
        private val manager = context.getSystemService(UiModeManager::class.java)
        private val executor = context.mainExecutor
        private val listener = UiModeManager.ContrastChangeListener { onChange() }
        val increased get() = (manager?.contrast ?: 0f) > 0f

        fun attach() { manager?.addContrastChangeListener(executor, listener) }
        fun detach() { manager?.removeContrastChangeListener(listener) }
    }
}

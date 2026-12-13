package dev.xrack.platform

import android.content.ComponentCallbacks2

// Older versions also report foreground pressure through the deprecated running levels.
@Suppress("DEPRECATION")
internal fun shouldTrimRenderCaches(level: Int): Boolean =
    level >= ComponentCallbacks2.TRIM_MEMORY_RUNNING_LOW

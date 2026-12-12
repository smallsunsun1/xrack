package dev.xrack.platform

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.annotation.MainThread

/** System link handoff for an Activity embedding XRack. */
object XRackAppLinks {
    private val absoluteScheme = Regex("[A-Za-z][A-Za-z0-9+.-]*")
    private val reservedSchemes = setOf("file", "content", "intent", "android-app", "javascript", "data", "blob")

    /** Returns whether Android accepted the launch. Call from a user interaction. */
    @MainThread
    fun openExternalUrl(activity: Activity, url: String): Boolean {
        val uri = externalUri(Uri.parse(url))
        require(uri != null) { "Provide an absolute external URL with whitespace and controls encoded." }
        return launch(activity, externalIntent(uri))
    }

    /** Opens Android settings for the host's own application. */
    @MainThread
    fun openAppSettings(activity: Activity): Boolean = launch(activity, settingsIntent(activity))

    /** Extract a link from either the launch Intent or onNewIntent. Validate your app's routes before using it. */
    fun incomingUrl(intent: Intent?): Uri? =
        intent?.takeIf { it.action == Intent.ACTION_VIEW }?.data?.let(::externalUri)

    internal fun launch(activity: Activity, intent: Intent): Boolean = try {
        activity.startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

    internal fun settingsIntent(activity: Activity): Intent =
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))

    internal fun externalIntent(uri: Uri): Intent =
        Intent(Intent.ACTION_VIEW, uri).addCategory(Intent.CATEGORY_BROWSABLE)

    internal fun externalUri(uri: Uri): Uri? {
        val scheme = uri.scheme ?: return null
        if (!absoluteScheme.matches(scheme) || uri.toString().any { it.isWhitespace() || it.isISOControl() }) {
            return null
        }
        val normalized = uri.normalizeScheme()
        if (normalized.scheme in reservedSchemes) return null
        if ((normalized.scheme == "http" || normalized.scheme == "https") && normalized.host.isNullOrEmpty()) {
            return null
        }
        return normalized
    }
}

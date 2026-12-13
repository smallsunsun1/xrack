package dev.xrack.platform

import android.app.Activity
import android.net.Uri

/** System hand-offs. The result means a handler accepted the request. */
object XRackSystemDestinations {
    fun showLocation(activity: Activity, latitude: Double, longitude: Double): Boolean {
        require(latitude in -90.0..90.0 && longitude in -180.0..180.0)
        val coordinates = "$latitude,$longitude"
        return XRackAppLinks.openExternalUrl(activity, "geo:$coordinates?q=$coordinates")
    }

    /** Open Google Play subscription management. Does not grant entitlements. */
    fun manageSubscriptions(activity: Activity, sku: String? = null): Boolean {
        val url = Uri.parse("https://play.google.com/store/account/subscriptions").buildUpon()
        if (sku != null) {
            require(sku.isNotBlank())
            url.appendQueryParameter("sku", sku).appendQueryParameter("package", activity.packageName)
        }
        return XRackAppLinks.openExternalUrl(activity, url.build().toString())
    }
}

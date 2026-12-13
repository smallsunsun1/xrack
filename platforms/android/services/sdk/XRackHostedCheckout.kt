package dev.xrack.platform

import android.app.Activity
import java.net.URI
import java.util.concurrent.atomic.AtomicBoolean

/** A server-created checkout for a physical order. A return asks the backend for status. */
class XRackHostedCheckout(
    private val order: String,
    checkoutHost: String,
    private val checkoutUrl: String,
    private val returnUrl: String,
) {
    private val pending = AtomicBoolean(true)

    init {
        require(order.isNotBlank())
        require(https(checkoutUrl).host == checkoutHost) { "Unexpected checkout origin" }
        require(https(returnUrl).rawFragment == null && returnUrl != checkoutUrl) { "Invalid return URL" }
    }

    /** Call from an explicit user gesture. Returns whether Android accepted the URL. */
    fun open(activity: Activity): Boolean {
        check(pending.get()) { "Checkout is no longer pending" }
        return XRackAppLinks.openExternalUrl(activity, checkoutUrl)
    }

    /** Returns the original order ID once, never a payment decision from the browser. */
    fun takeStatusRequest(incoming: String): String? =
        if (incoming == returnUrl && pending.compareAndSet(true, false)) order else null

    fun cancel() { pending.set(false) }

    private fun https(value: String): URI {
        require(value.all { it.code in 33..126 } && '\\' !in value)
        val uri = URI.create(value)
        require(uri.scheme == "https" && !uri.host.isNullOrEmpty() && uri.rawAuthority == uri.host &&
            !uri.rawPath.isNullOrEmpty() && uri.rawPath != "/") { "Expected HTTPS with a host and session path" }
        return uri
    }
}
